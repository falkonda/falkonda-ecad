//! Looks for new versions while a window is open, without ever being in the way.

use crate::release::{Release, Source, newest};
use crate::{Memory, Place, Result, Then, Version};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The start belongs to the person.
const FIRST: Duration = Duration::from_secs(8);
/// How often it is seen whether it is time to look again.
const NAP: Duration = Duration::from_secs(1800);
/// So long after it looked it looks again, also across starts. GitHub answers 60 times an hour without a login.
const PAUSE: u64 = 4 * 3600;
/// So long a new version has to run until it is trusted.
const PROOF: Duration = Duration::from_secs(60);

/// What there is to say about new versions.
#[derive(Clone, PartialEq, Debug)]
pub enum Step {
    /// Nobody has looked since the start.
    Quiet,
    Looking,
    /// There is nothing newer.
    Newest,
    /// It is fetched as soon as a person wants it.
    Found(Release),
    /// How much of it is here, from 0 to 1. At 1 it is checked and unpacked, which is not finished yet.
    Coming(Release, f32),
    /// It takes the place of the version of now when a person wants to restart.
    Ready(Release),
    /// It did not work, and why. With `by_hand` somebody waits for the answer.
    Failed { why: String, by_hand: bool },
}

enum Call {
    Look,
    Fetch,
    /// The window has shown its first picture.
    Shown,
}

pub struct Renewal {
    pub place: Place,
    step: Arc<Mutex<Step>>,
    alone: Arc<AtomicBool>,
    calls: Sender<Call>,
}

struct Worker {
    source: Source,
    place: Place,
    step: Arc<Mutex<Step>>,
    alone: Arc<AtomicBool>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

impl Renewal {
    /// Begins with it in the background. With `alone` it looks every few hours and fetches what is new;
    /// without, nothing is ever asked before a person does. `wake` is called when there is something
    /// new to show.
    pub fn new(source: Source, place: Place, alone: bool, wake: Arc<dyn Fn() + Send + Sync>) -> Renewal {
        place.tidy();
        // Another program may have been installed here before, and what it fetched is not for this one.
        let first = place.ready().filter(|r| r.is_of(&source)).map_or(Step::Quiet, Step::Ready);
        let step = Arc::new(Mutex::new(first));
        let alone = Arc::new(AtomicBool::new(alone));
        let (calls, todo) = channel();
        let worker = Worker {
            source,
            place: place.clone(),
            step: step.clone(),
            alone: alone.clone(),
            wake,
        };
        std::thread::spawn(move || worker.run(&todo));
        Renewal { place, step, alone, calls }
    }

    pub fn step(&self) -> Step {
        self.step.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn looks_alone(&self, alone: bool) {
        self.alone.store(alone, SeqCst);
    }

    /// Looks now.
    pub fn look(&self) {
        let _ = self.calls.send(Call::Look);
    }

    /// Fetches what was found.
    pub fn fetch(&self) {
        let _ = self.calls.send(Call::Fetch);
    }

    /// To be called once there is a picture: from then on a new version proves that it works.
    pub fn shown(&self) {
        let _ = self.calls.send(Call::Shown);
    }

    /// Seconds since GitHub was asked, if it ever was.
    pub fn looked(&self) -> Option<u64> {
        let at = self.place.memory().looked;
        (at > 0).then(|| now().saturating_sub(at))
    }

    /// The version that did not work here or was left again. It only comes back when a person looks for it.
    pub fn left(&self) -> Option<Version> {
        self.place.memory().failed.filter(|v| *v > self.place.now)
    }

    /// Puts the version that is ready in place. See [`Place::install`].
    pub fn install(&self, file: Option<&Path>) -> Result<Version> {
        let Step::Ready(release) = self.step() else { return Err("There is no new version yet".into()) };
        self.place.install(&release, Then::Open(file)).inspect_err(|e| {
            // One that does not run here is gone already.
            if self.place.ready().is_none() {
                let failed = Step::Failed { why: e.to_string(), by_hand: true };
                *self.step.lock().unwrap_or_else(PoisonError::into_inner) = failed;
            }
        })?;
        Ok(release.version)
    }

    /// What has to be said once after a start: a new version is here, or it did not work.
    pub fn greeting(&self) -> Option<String> {
        let m = self.place.memory();
        let now = self.place.now;
        if let Some(failed) = m.failed.filter(|_| !m.told) {
            let _ = Memory::change(&self.place.home, |m| m.told = true);
            return Some(format!("Version {failed} did not open here, so {now} is back"));
        }
        self.place.is_proving().then(|| format!("This is version {now} now"))
    }
}

impl Worker {
    fn say(&self, step: Step) {
        *self.step.lock().unwrap_or_else(PoisonError::into_inner) = step;
        (self.wake)();
    }

    fn step(&self) -> Step {
        self.step.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn run(&self, todo: &Receiver<Call>) {
        let mut next = Instant::now() + FIRST;
        let mut proof: Option<Instant> = None;
        loop {
            let until = proof.map_or(next, |p| p.min(next));
            match todo.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(Call::Look) => self.look(true),
                Ok(Call::Fetch) => {
                    if let Step::Found(release) = self.step() {
                        self.fetch(release, true);
                    }
                }
                Ok(Call::Shown) => proof = Some(Instant::now() + PROOF),
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {
                    if proof.is_some_and(|p| p <= Instant::now()) {
                        proof = None;
                        self.place.is_proven();
                    }
                    if next <= Instant::now() {
                        next = Instant::now() + NAP;
                        let is_due = now().abs_diff(self.place.memory().looked) >= PAUSE;
                        if self.alone.load(SeqCst) && is_due {
                            self.look(false);
                        }
                    }
                }
            }
        }
    }

    fn look(&self, by_hand: bool) {
        let before = self.step();
        if by_hand {
            self.say(Step::Looking);
        }
        let found = newest(&self.source, self.place.now);
        if found.is_ok() {
            let _ = Memory::change(&self.place.home, |m| m.looked = now());
        }
        let failed = self.place.memory().failed;
        match found {
            Ok(r) if r.version <= self.place.now => self.say(Step::Newest),
            Ok(r) if self.place.ready().is_some_and(|here| here == r) => self.say(Step::Ready(r)),
            // It did not work here before, so a person has to want it.
            Ok(r) if failed == Some(r.version) => {
                self.say(if by_hand { Step::Found(r) } else { Step::Quiet });
            }
            Ok(r) if self.alone.load(SeqCst) => self.fetch(r, by_hand),
            Ok(r) => self.say(Step::Found(r)),
            // One that is ready stays so.
            Err(_) if matches!(before, Step::Ready(_)) => self.say(before),
            Err(e) => self.say(Step::Failed { why: e.to_string(), by_hand }),
        }
    }

    fn fetch(&self, release: Release, by_hand: bool) {
        self.say(Step::Coming(release.clone(), 0.0));
        match self.bring(&release, by_hand) {
            Ok(()) => self.say(Step::Ready(release)),
            // The person has just switched it off.
            Err(_) if !by_hand && !self.alone.load(SeqCst) => self.say(Step::Found(release)),
            Err(e) => self.say(Step::Failed { why: e.to_string(), by_hand }),
        }
    }

    fn bring(&self, release: &Release, by_hand: bool) -> Result<()> {
        let _lock = self.place.lock()?;
        // Another window may have fetched it meanwhile.
        if self.place.ready().as_ref() == Some(release) {
            return Ok(());
        }
        let file = self.place.room_for(release)?;
        let mut told = 0.0;
        release.fetch(&self.source, &file, |here| {
            let share = here as f32 / release.bytes.max(1) as f32;
            if share - told >= 0.01 {
                told = share;
                self.say(Step::Coming(release.clone(), share));
            }
            by_hand || self.alone.load(SeqCst)
        })?;
        // The last hundredth is not told above, and unpacking takes a while.
        self.say(Step::Coming(release.clone(), 1.0));
        self.place.unpack(release, &file)
    }
}

/// Does all of it at once, for a command. `say` is told what happens.
pub fn renew(source: &Source, place: &Place, mut say: impl FnMut(&str)) -> Result<Option<Version>> {
    let release = newest(source, place.now)?;
    if release.version <= place.now {
        return Ok(None);
    }
    if place.ready().as_ref() != Some(&release) {
        let _lock = place.lock()?;
        say(&format!("fetching version {} ({} MB)", release.version, release.bytes / 1_000_000));
        let file = place.room_for(&release)?;
        release.fetch(source, &file, |_| true)?;
        place.unpack(&release, &file)?;
    }
    place.install(&release, Then::Nothing)?;
    Ok(Some(release.version))
}
