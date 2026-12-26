//! The current that a processor takes, by what it does.

/// Amperes while it computes and while it only waits for an interrupt.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub(crate) struct Need {
    pub works: f64,
    pub waits: f64,
}

impl Need {
    /// The same whether it computes or not.
    pub fn flat(amps: f64) -> Need {
        Need { works: amps, waits: amps }
    }

    /// Whether the supply of a board would notice the step from one to the other: a milliampere, or into
    /// sleep and out of it.
    pub fn is_far(self, from: Need) -> bool {
        let (a, b) = (self.waits, from.waits);
        (a - b).abs() > 1e-3 || a.max(b) > 5.0 * a.min(b).max(1e-7)
    }
}

/// Adds up the charge.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Meter {
    pub need: Need,
    /// Seconds until which it is counted, and how many of them it had only waited by then.
    at: f64,
    waited: f64,
    /// Ampere seconds.
    charge: f64,
}

impl Meter {
    /// The charge until a moment, if nothing but its waiting has changed since the last one.
    pub fn charge(&self, now: f64, waited: f64) -> f64 {
        let span = (now - self.at).max(0.0);
        let waited = (waited - self.waited).clamp(0.0, span);
        self.charge + (span - waited) * self.need.works + waited * self.need.waits
    }

    /// From this moment on it needs something else. Whether that is much more or less.
    pub fn change(&mut self, now: f64, waited: f64, need: Need) -> bool {
        self.charge = self.charge(now, waited);
        (self.at, self.waited) = (now, waited);
        let old = std::mem::replace(&mut self.need, need);
        need.is_far(old)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_and_waiting_count_as_long_as_they_last() {
        let mut meter = Meter::default();
        assert!(meter.change(1.0, 0.0, Need { works: 0.03, waits: 0.01 }));
        // Two seconds, half a second of them without anything to do.
        assert!((meter.charge(3.0, 0.5) - (1.5 * 0.03 + 0.5 * 0.01)).abs() < 1e-12);
        assert!(!meter.change(3.0, 0.5, Need { works: 0.03, waits: 0.0101 }));
        assert!(meter.change(3.0, 0.5, Need::flat(7e-6)));
        assert!((meter.charge(1003.0, 0.5) - 0.05 - 7e-3).abs() < 1e-12);
    }
}
