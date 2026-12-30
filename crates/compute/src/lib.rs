//! What of the computer heavy work may use. The person chooses it once, and everything that takes
//! long keeps to it: routing, placement, simulation, copper fills.
//!
//! ```
//! use ecad_compute::{Choice, Compute};
//! use rayon::prelude::*;
//!
//! let compute = Compute::new(Choice::default());
//! let sum: u64 = compute.pool.install(|| (0..1000u64).into_par_iter().sum());
//! assert_eq!(sum, 499_500);
//! ```

use rayon::{ThreadPool, ThreadPoolBuilder};
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// What the person has chosen.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Choice {
    /// Processor cores. `None` leaves one free, so that the window stays quick.
    pub cores: Option<NonZeroUsize>,
}

impl Choice {
    /// The cores that will be used on this computer.
    pub fn cores_here(&self) -> usize {
        self.cores_of(cores())
    }

    fn cores_of(&self, all: usize) -> usize {
        match self.cores {
            Some(n) => n.get().min(all),
            None => all.saturating_sub(1).max(1),
        }
    }
}

/// The processor cores of this computer that programs may use.
pub fn cores() -> usize {
    std::thread::available_parallelism().map_or(1, NonZeroUsize::get)
}

/// What work runs on. Everything in `pool.install` or `pool.spawn` keeps to the chosen cores.
///
/// A fault in work given to `pool.spawn` ends that work only, not the program. Whoever waits for its
/// answer finds the other end of the channel gone, and has to take that for an answer.
#[derive(Clone, Debug)]
pub struct Compute {
    pub pool: Arc<ThreadPool>,
    faults: Arc<AtomicU32>,
}

impl Compute {
    pub fn new(choice: Choice) -> Compute {
        Compute::watched(choice, || {})
    }

    /// Calls `wake` when work has ended with a fault.
    pub fn watched(choice: Choice, wake: impl Fn() + Send + Sync + 'static) -> Compute {
        let faults = Arc::new(AtomicU32::new(0));
        let count = faults.clone();
        let pool = ThreadPoolBuilder::new()
            .num_threads(choice.cores_here())
            .thread_name(|i| format!("work {i}"))
            // Without one, rayon ends the whole program.
            .panic_handler(move |_| {
                count.fetch_add(1, Relaxed);
                wake();
            });
        Compute { pool: Arc::new(pool.build().expect("threads can be started")), faults }
    }

    /// How many times work has ended with a fault since this was asked last.
    pub fn take_faults(&self) -> u32 {
        self.faults.swap(0, Relaxed)
    }
}

/// Lets the window follow work that takes long, and stop it. Both sides hold on to the same one.
#[derive(Debug, Default)]
pub struct Watch {
    own: Arc<Counts>,
    whole: Option<Arc<Counts>>,
    /// Its progress does not count for the whole.
    is_quiet: bool,
}

#[derive(Debug, Default)]
struct Counts {
    stopped: AtomicBool,
    done: AtomicU32,
    total: AtomicU32,
    stage: Mutex<&'static str>,
    tries: Mutex<Option<Tries>>,
    /// Steps of any kind, always the same for the same work, and with how many it has to end.
    steps: AtomicU64,
    limit: Option<Arc<AtomicU64>>,
    /// The work that this is a part of. It stops with that.
    above: Option<Arc<Counts>>,
    time: Mutex<Option<Time>>,
}

/// When a work has to end, and when it should begin to finish.
#[derive(Clone, Copy, Debug)]
struct Time {
    late: Instant,
    over: Instant,
}

impl Counts {
    /// This and all that it is a part of.
    fn line(&self) -> impl Iterator<Item = &Counts> {
        std::iter::successors(Some(self), |c| c.above.as_deref())
    }
}

/// Where a search is that tries again and again, and ends when nothing better comes. How many tries it takes
/// is not known before, only how many it takes at most.
#[derive(Clone, Copy, Debug)]
pub struct Tries {
    /// From 1 on.
    pub now: u32,
    pub most: u32,
    /// When the first one began, and this one.
    first: Instant,
    since: Instant,
}

impl Tries {
    /// How long it takes at most from now on, if the others take as long as those before. Nothing is known in
    /// the first try.
    pub fn left(&self) -> Option<Duration> {
        self.left_at(Instant::now())
    }

    fn left_at(&self, now: Instant) -> Option<Duration> {
        let before = self.now.checked_sub(1).filter(|n| *n > 0)?;
        let all = (self.since - self.first) / before * (self.most + 1).saturating_sub(self.now);
        Some(all.saturating_sub(now.saturating_duration_since(self.since)))
    }
}

/// Several works that do the same in different ways, at once. When one succeeds, the others get some more
/// steps than it needed, and then they stop. It counts steps and not time, so what comes out does not depend
/// on the computer, as long as works that took [too many](Race::is_too_slow) steps do not count, also if
/// they came to an end.
#[derive(Clone, Debug)]
pub struct Race {
    limit: Arc<AtomicU64>,
}

impl Race {
    /// No work may take more than so many steps.
    pub fn new(most: u64) -> Race {
        Race { limit: Arc::new(AtomicU64::new(most)) }
    }

    /// For one of the works. It is a [part](Watch::part) of the whole.
    pub fn part(&self, whole: &Watch) -> Watch {
        let own = Counts { limit: Some(self.limit.clone()), above: Some(whole.own.clone()), ..Counts::default() };
        Watch { own: Arc::new(own), ..whole.part() }
    }

    /// One succeeded, and the others may take so many steps in all.
    pub fn others_may(&self, steps: u64) {
        self.limit.fetch_min(steps, Relaxed);
    }

    pub fn is_too_slow(&self, steps: u64) -> bool {
        steps > self.limit.load(Relaxed)
    }
}

impl Watch {
    /// For one of several works that run at once. Its progress counts for the whole, and it stops
    /// with the whole.
    pub fn part(&self) -> Watch {
        let own = Counts { above: Some(self.own.clone()), ..Counts::default() };
        Watch { own: Arc::new(own), whole: Some(self.own.clone()), is_quiet: false }
    }

    /// For a small step of a work that counts in other units. It stops with the whole, and nothing
    /// else.
    pub fn quiet_part(&self) -> Watch {
        Watch { is_quiet: true, ..self.part() }
    }

    /// Asks the work to end soon and to give what it has.
    pub fn stop(&self) {
        self.own.stopped.store(true, Relaxed);
    }

    /// The work has so much time from now on. It should look for nothing new [some time before](Watch::is_late) that.
    pub fn end_in(&self, most: Duration) {
        /// This part of the time is for finishing.
        const LAST: u32 = 10;
        let now = Instant::now();
        *self.own.time.lock().unwrap() = Some(Time { late: now + most - most / LAST, over: now + most });
    }

    pub fn is_stopped(&self) -> bool {
        self.is_over(|t| t.over)
    }

    /// Whether the time is nearly up, and the work should only finish what it has. Also if it is stopped.
    pub fn is_late(&self) -> bool {
        self.is_over(|t| t.late)
    }

    /// How much time there is until it is [late](Watch::is_late), if there is an end at all.
    pub fn left(&self) -> Option<Duration> {
        let late = self.own.line().filter_map(|c| Some(c.time.lock().unwrap().as_ref()?.late)).min()?;
        Some(late.saturating_duration_since(Instant::now()))
    }

    fn is_over(&self, end: impl Fn(&Time) -> Instant) -> bool {
        let is_slow = |c: &Counts| c.limit.as_ref().is_some_and(|l| c.steps.load(Relaxed) > l.load(Relaxed));
        let is_over = |c: &Counts| c.time.lock().unwrap().is_some_and(|t| Instant::now() >= end(&t));
        self.own.line().any(|c| c.stopped.load(Relaxed) || is_slow(c) || is_over(c))
    }

    /// Whether this belongs to a [`Race`], where other works want the cores too.
    pub fn is_in_race(&self) -> bool {
        self.own.line().any(|c| c.limit.is_some())
    }

    /// Counts steps of the work, for a [`Race`].
    pub fn took(&self, steps: u64) {
        self.own.steps.fetch_add(steps, Relaxed);
    }

    /// How many steps the work took so far.
    pub fn steps(&self) -> u64 {
        self.own.steps.load(Relaxed)
    }

    /// Says what the work does now, such as "placing the parts". What was counted before is over then, so the
    /// whole begins to count anew. No part of it may still be at work.
    pub fn begin(&self, stage: &'static str) {
        if self.whole.is_none() {
            self.own.done.store(0, Relaxed);
            self.own.total.store(0, Relaxed);
        }
        let counts = self.whole.as_ref().filter(|_| !self.is_quiet).unwrap_or(&self.own);
        *counts.stage.lock().unwrap() = stage;
    }

    /// What was said last, or nothing.
    pub fn stage(&self) -> &'static str {
        *self.own.stage.lock().unwrap()
    }

    /// Says which try begins, from 1 on, and how many there are at most.
    pub fn begin_try(&self, now: u32, most: u32) {
        let mut tries = self.own.tries.lock().unwrap();
        let since = Instant::now();
        let first = tries.filter(|_| now > 1).map_or(since, |t| t.first);
        *tries = Some(Tries { now, most, first, since });
    }

    /// The try that was said last, if the work is of that kind.
    pub fn tries(&self) -> Option<Tries> {
        *self.own.tries.lock().unwrap()
    }

    /// Says how far the work is.
    pub fn set(&self, done: u32, total: u32) {
        let old = (self.own.done.swap(done, Relaxed), self.own.total.swap(total, Relaxed));
        if let Some(whole) = self.whole.as_ref().filter(|_| !self.is_quiet) {
            // Adding goes around at the end of the numbers, so this also takes away.
            whole.done.fetch_add(done.wrapping_sub(old.0), Relaxed);
            whole.total.fetch_add(total.wrapping_sub(old.1), Relaxed);
        }
    }

    /// How much is done, and of how much. The two may come from different moments.
    pub fn progress(&self) -> (u32, u32) {
        (self.own.done.load(Relaxed), self.own.total.load(Relaxed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_core_stays_free_unless_said_otherwise() {
        let automatic = Choice::default();
        assert_eq!([1, 2, 8].map(|all| automatic.cores_of(all)), [1, 1, 7]);
        let six = Choice { cores: NonZeroUsize::new(6) };
        // Settings may come from a larger computer.
        assert_eq!([1, 6, 8].map(|all| six.cores_of(all)), [1, 6, 6]);
        assert_eq!(Compute::new(six).pool.current_num_threads(), six.cores_here());
    }

    #[test]
    fn a_fault_ends_the_work_and_not_the_program() {
        let (woken, wakes) = std::sync::mpsc::channel();
        let compute = Compute::watched(Choice::default(), move || woken.send(()).unwrap_or(()));
        let (send, answer) = std::sync::mpsc::channel::<()>();
        compute.pool.spawn(move || {
            let _send = send;
            panic!("on purpose, for this test");
        });
        assert!(answer.recv().is_err(), "nobody waits for ever");
        wakes.recv().unwrap();
        assert_eq!([compute.take_faults(), compute.take_faults()], [1, 0]);
        assert_eq!(compute.pool.install(|| 6 * 7), 42, "it goes on working");
    }

    #[test]
    fn work_can_be_followed_and_stopped() {
        let watch = Arc::new(Watch::default());
        let (compute, own) = (Compute::new(Choice::default()), watch.clone());
        let (send, ended) = std::sync::mpsc::channel();
        compute.pool.spawn(move || {
            let mut done = 0;
            while !own.is_stopped() {
                done += 1;
                own.set(done, u32::MAX);
                std::thread::yield_now();
            }
            send.send(done).unwrap();
        });
        while watch.progress().0 < 3 {
            std::thread::yield_now();
        }
        watch.stop();
        let done = ended.recv().unwrap();
        assert_eq!(watch.progress(), (done, u32::MAX));
    }

    #[test]
    fn the_slow_ones_of_a_race_stop() {
        let (whole, race) = (Watch::default(), Race::new(1000));
        let (quick, slow) = (race.part(&whole), race.part(&whole));
        quick.took(30);
        slow.took(50);
        race.others_may(2 * quick.steps());
        assert_eq!([&quick, &slow].map(Watch::is_stopped), [false, false]);
        slow.took(11);
        assert_eq!([&quick, &slow, &whole].map(Watch::is_stopped), [false, true, false]);
        let part = quick.part();
        assert_eq!([&quick, &part, &whole].map(Watch::is_in_race), [true, true, false]);
        // A part of a part stops with the whole, too.
        whole.stop();
        assert!(part.is_stopped());
        assert!(race.is_too_slow(slow.steps()) && !race.is_too_slow(quick.steps()));
        whole.stop();
        assert!(quick.is_stopped());
    }

    #[test]
    fn some_time_is_left_to_finish() {
        let whole = Watch::default();
        let part = whole.part();
        whole.end_in(Duration::from_secs(1000));
        assert!(!part.is_late());
        let mut time = whole.own.time.lock().unwrap().unwrap();
        assert_eq!(time.over - time.late, Duration::from_secs(100));
        time.late = Instant::now();
        *whole.own.time.lock().unwrap() = Some(time);
        assert_eq!((part.is_late(), part.is_stopped()), (true, false));
        whole.stop();
        assert!(part.is_stopped());
        let short = Watch::default();
        short.end_in(Duration::ZERO);
        assert!(short.is_late() && short.is_stopped());
    }

    /// A bar stood at 100 % while the next try had long begun.
    #[test]
    fn each_stage_counts_anew() {
        let whole = Watch::default();
        whole.begin("laying tracks");
        whole.part().set(9, 9);
        assert_eq!(whole.progress(), (9, 9));
        whole.begin("placing the parts");
        assert_eq!((whole.progress(), whole.stage()), ((0, 0), "placing the parts"));
        let next = whole.part();
        next.set(2, 9);
        next.begin("filling");
        assert_eq!((whole.progress(), whole.stage()), ((2, 9), "filling"));
    }

    #[test]
    fn a_search_says_how_long_it_takes_at_most() {
        let watch = Watch::default();
        assert!(watch.tries().is_none());
        watch.begin_try(1, 12);
        assert!(watch.tries().unwrap().left().is_none());
        watch.begin_try(2, 12);
        let first = Instant::now();
        let s = Duration::from_secs;
        // Two tries took 10 s each, so ten more take 100 s, and 4 of those are over.
        let t = Tries { now: 3, most: 12, first, since: first + s(20) };
        assert_eq!(t.left_at(first + s(24)), Some(s(96)));
        assert_eq!(t.left_at(first + s(900)), Some(s(0)));
    }

    #[test]
    fn parts_count_for_the_whole() {
        let whole = Watch::default();
        let (a, b) = (whole.part(), whole.part());
        a.set(3, 10);
        b.set(5, 20);
        a.set(1, 10);
        assert_eq!((a.progress(), whole.progress()), ((1, 10), (6, 30)));
        b.stop();
        assert_eq!([&a, &b, &whole].map(Watch::is_stopped), [false, true, false]);
        let c = whole.quiet_part();
        c.set(7, 7);
        assert_eq!((c.progress(), whole.progress()), ((7, 7), (6, 30)));
        whole.stop();
        assert!(a.is_stopped() && c.is_stopped());
    }
}
