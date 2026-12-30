//! A board that bends, in the 3D view: how far it is folded, and where all of it is then.

use ecad_geom::Pt;
use ecad_render3d::Bent;
use ecad_space::{Folded, Part, Place, Space, Stand};

/// Seconds to fold it when the view opens.
const SWING: f32 = 0.9;

/// How far a board is folded, from 0 to 1, and how it goes there.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Fold {
    /// What one chose. It stays while the flat board is shown.
    pub wanted: f64,
    now: f64,
    from: f64,
    to: f64,
    /// The part of the way that is done.
    time: f32,
    seconds: f32,
}

impl Default for Fold {
    fn default() -> Fold {
        Fold { wanted: 1.0, now: 0.0, from: 0.0, to: 0.0, time: 1.0, seconds: SWING }
    }
}

impl Fold {
    pub fn now(&self) -> f64 {
        self.now
    }

    /// Where it comes to rest.
    pub fn goal(&self) -> f64 {
        self.to
    }

    pub fn is_moving(&self) -> bool {
        self.time < 1.0
    }

    /// There at once.
    pub fn set(&mut self, to: f64) {
        (self.now, self.from, self.to, self.time) = (to, to, to, 1.0);
    }

    pub fn open(&mut self) {
        self.go(self.wanted, SWING);
    }

    pub fn flatten(&mut self, seconds: f32) {
        self.go(0.0, seconds);
    }

    fn go(&mut self, to: f64, seconds: f32) {
        if self.to != to {
            (self.from, self.to, self.time, self.seconds) = (self.now, to, 0.0, seconds);
        }
    }

    /// Tells whether it moved.
    pub fn advance(&mut self, dt: f32) -> bool {
        if !self.is_moving() {
            return false;
        }
        self.time = (self.time + dt / self.seconds).min(1.0);
        let t = f64::from(self.time);
        self.now = if self.time < 1.0 { self.from + (self.to - self.from) * t * t * (3.0 - 2.0 * t) } else { self.to };
        true
    }
}

/// The board as it is folded now.
pub(crate) struct Folding {
    pub folded: Folded,
    pub stands: Vec<Stand>,
    pub parts: Vec<Part>,
}

impl Folding {
    pub fn new(folded: Folded, space: &Space, now: f64) -> Folding {
        let mut out = Folding { folded, stands: Vec::new(), parts: Vec::new() };
        out.place(space, now);
        out
    }

    pub fn place(&mut self, space: &Space, now: f64) {
        (self.stands, self.parts) = self.at(space, now);
    }

    /// How all of it would be if it was folded that far.
    pub fn at(&self, space: &Space, far: f64) -> (Vec<Stand>, Vec<Part>) {
        (self.folded.stand(&|_| far), self.folded.parts(&space.parts, &|_| far))
    }

    pub fn bent(&self) -> Bent<'_> {
        Bent { plates: &self.folded.plates, stands: &self.stands, parts: &self.parts }
    }

    /// Where the board around a point is.
    pub fn place_at(&self, p: Pt, far: f64) -> Place {
        self.folded.place_at(p, &|_| far)
    }
}
