//! What loudspeakers and buzzers of a running board sound like, ready to be played.

use super::world::Device;
use crate::sounder::{self, Sort};
use crate::view::View;
use ecad_chips::Act;
use ecad_board::NetId;
use ecad_roles::{Kind, PadRef};
use std::collections::VecDeque;
use std::f64::consts::TAU;

/// Samples in a second.
pub const RATE: u32 = 48_000;
const STEP: f64 = 1.0 / RATE as f64;
/// Chips are heard so many seconds late, so that the numbers on both sides of a sample are there.
const LATE: f64 = 1e-3;
/// Numbers further apart than this have silence between them, in seconds.
const GAP: f64 = 1.0 / 3000.0;
/// One with a tone of its own begins at this part of its voltage.
const BEGINS: f64 = 0.4;
/// A buzzer whose voltage hasn't changed for so many seconds gets no tone.
const STILL: f64 = 0.02;
/// How loud 1 W from a loudspeaker, a buzzer at its voltage and 1 V for headphones are. True ones are
/// a hundred times weaker in power than the loudspeaker, but have to be heard here as well.
const WATT: f64 = 0.35;
const BUZZ: f64 = 0.25;
const VOLT: f64 = 0.3;

/// A loudspeaker or buzzer, and what it plays.
#[derive(Clone, PartialEq, Debug)]
pub struct Heard {
    pub part: u32,
    /// What it is, for people.
    pub name: &'static str,
    /// The voltage at it that changes, as its root mean square over the last tenth of a second.
    pub volts: f64,
    /// The tone that it plays, if it plays one.
    pub hertz: Option<f64>,
    /// What it sounded like since the last time, from -1 to 1 for each side, [`RATE`] a second.
    pub samples: Vec<[f32; 2]>,
}

/// What somebody hears who sits in front of the board.
pub fn together(heard: &[Heard]) -> Vec<[f32; 2]> {
    let long = heard.iter().map(|h| h.samples.len()).max().unwrap_or(0);
    let of = |i: usize| {
        let mut sum = [0.0; 2];
        for s in heard.iter().filter_map(|h| h.samples.get(i)) {
            sum = [sum[0] + s[0], sum[1] + s[1]];
        }
        // What is too loud gets rounder instead of being cut.
        sum.map(|v: f32| if v.abs() < 0.7 { v } else { v.signum() * (0.7 + 0.3 * ((v.abs() - 0.7) / 0.3).tanh()) })
    };
    (0..long).map(of).collect()
}

/// Where the voltage comes from.
#[derive(Clone, Debug)]
pub(super) enum From {
    /// Two nodes of the circuit.
    Circuit([usize; 2]),
    /// A chip, by its place among the devices.
    Chip(usize),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Way {
    Part(Sort),
    /// What comes out of a converter, as with headphones.
    Line,
}

/// Lets through what is near a frequency (the band-pass of the cookbook by R. Bristow-Johnson).
#[derive(Clone, Copy, Debug)]
struct Band {
    gain: f64,
    a1: f64,
    a2: f64,
    x: [f64; 2],
    y: [f64; 2],
}

impl Band {
    fn new(hertz: f64) -> Band {
        const SHARP: f64 = 2.0;
        let w = TAU * hertz.min(20e3) * STEP;
        let alpha = w.sin() / (2.0 * SHARP);
        let a0 = 1.0 + alpha;
        Band { gain: alpha / a0, a1: -2.0 * w.cos() / a0, a2: (1.0 - alpha) / a0, x: [0.0; 2], y: [0.0; 2] }
    }

    fn next(&mut self, x: f64) -> f64 {
        let y = self.gain * (x - self.x[1]) - self.a1 * self.y[0] - self.a2 * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// Finds the tone of a voltage by where it goes up through its middle.
#[derive(Clone, Copy, Debug, Default)]
struct Ear {
    middle: f64,
    square: f64,
    is_up: bool,
    last: f64,
    period: f64,
}

impl Ear {
    fn hear(&mut self, now: f64, v: f64) {
        const SLOW: f64 = STEP / 0.03;
        self.middle += (v - self.middle) * SLOW;
        let v = v - self.middle;
        self.square += (v * v - self.square) * SLOW;
        let edge = 0.2 * self.square.sqrt();
        if !self.is_up && v > edge {
            let new = now - self.last;
            // Slowly, unless it is a new tone.
            let is_new = (new - self.period).abs() > 0.2 * self.period;
            self.period = if is_new { new } else { self.period + 0.1 * (new - self.period) };
            (self.is_up, self.last) = (true, now);
        } else if self.is_up && v < -edge {
            self.is_up = false;
        }
    }

    fn hertz(&self, now: f64) -> Option<f64> {
        let is_there = self.volts() > 1e-3 && now - self.last < 0.05 && self.period > 0.0;
        is_there.then(|| 1.0 / self.period).filter(|h| *h > 20.0)
    }

    fn volts(&self) -> f64 {
        self.square.sqrt()
    }
}

#[derive(Clone, Debug)]
pub(super) struct Voice {
    pub part: u32,
    pub from: From,
    pub way: Way,
    /// How many samples are done.
    done: u64,
    /// The last moment and voltage, and what is added up of the sample that isn't done yet, in volt
    /// seconds.
    last: (f64, f64),
    sum: f64,
    numbers: VecDeque<(f64, [f32; 2])>,
    ear: Ear,
    band: Band,
    /// The slow part of each side, which no loudspeaker plays.
    slow: [f64; 2],
    turn: f64,
    level: f64,
    is_beeping: bool,
    /// When the voltage changed last by much, and from which one on.
    moved: (f64, f64),
    samples: Vec<[f32; 2]>,
}

impl Voice {
    pub fn new(part: u32, from: From, way: Way) -> Voice {
        let hertz = match way {
            Way::Part(Sort::Buzzer { hertz, .. } | Sort::Either { hertz, .. }) => hertz,
            _ => 1000.0,
        };
        Voice {
            part,
            from,
            way,
            done: 0,
            last: (0.0, 0.0),
            sum: 0.0,
            numbers: VecDeque::new(),
            ear: Ear::default(),
            band: Band::new(hertz),
            slow: [0.0; 2],
            turn: 0.0,
            level: 0.0,
            is_beeping: false,
            moved: (0.0, 0.0),
            samples: Vec::new(),
        }
    }

    /// The circuit has got to a moment, with this voltage. It went there in a straight line.
    pub fn follow(&mut self, now: f64, volts: f64) {
        let (from, old) = self.last;
        if now <= from {
            return;
        }
        let slope = (volts - old) / (now - from);
        let at = |t: f64| old + slope * (t - from);
        let mut begun = from;
        loop {
            let end = (self.done + 1) as f64 * STEP;
            let to = end.min(now);
            self.sum += (at(begun) + at(to)) / 2.0 * (to - begun).max(0.0);
            begun = to;
            if end > now {
                break;
            }
            let mean = self.sum / STEP;
            self.sum = 0.0;
            self.play([mean; 2]);
        }
        self.last = (now, volts);
    }

    /// Takes what a chip has made up to a moment.
    pub fn take(&mut self, now: f64, act: &mut dyn Act) {
        self.numbers.extend(act.sound());
        while (self.done + 1) as f64 * STEP <= now {
            let t = self.done as f64 * STEP - LATE;
            while self.numbers.len() > 3 && self.numbers[2].0 <= t {
                self.numbers.pop_front();
            }
            let at = |k: usize| self.numbers.get(k).copied();
            let volts = match (at(0), at(1), at(2)) {
                (Some(a), Some(b), Some(c)) if b.0 <= t && t < c.0 && c.0 - b.0 < GAP => {
                    let part = (t - b.0) / (c.0 - b.0);
                    let after = at(3).unwrap_or(c);
                    // A curve through all four (Catmull and Rom).
                    [0, 1].map(|s| {
                        let [p, q, r, s] = [a.1[s], b.1[s], c.1[s], after.1[s]].map(f64::from);
                        let turn = 2.0 * p - 5.0 * q + 4.0 * r - s + (3.0 * (q - r) + s - p) * part;
                        q + 0.5 * part * (r - p + part * turn)
                    })
                }
                (Some(a), Some(b), _) if a.0 <= t && t < b.0 && b.0 - a.0 < GAP => {
                    let part = (t - a.0) / (b.0 - a.0);
                    [0, 1].map(|s| f64::from(a.1[s]) * (1.0 - part) + f64::from(b.1[s]) * part)
                }
                _ => [0.0; 2],
            };
            self.play(volts);
        }
    }

    /// One more sample, with the voltages that it is made of.
    fn play(&mut self, volts: [f64; 2]) {
        let now = self.done as f64 * STEP;
        self.done += 1;
        self.ear.hear(now, (volts[0] + volts[1]) / 2.0);
        // Below 60 Hz a small loudspeaker gives nothing.
        let mut quick = [0.0; 2];
        for ((slow, v), out) in self.slow.iter_mut().zip(volts).zip(&mut quick) {
            *slow += (v - *slow) * TAU * 60.0 * STEP;
            *out = v - *slow;
        }
        let sound = match self.way {
            Way::Line => quick.map(|v| v * VOLT),
            Way::Part(Sort::Loudspeaker { ohms }) => quick.map(|v| v / ohms.sqrt() * WATT),
            Way::Part(Sort::Buzzer { volts, .. }) => {
                let own = self.band.next(quick[0]) + 0.15 * quick[0];
                [own / volts * 2.0 * BUZZ; 2]
            }
            Way::Part(Sort::Beeper { hertz, volts: own }) => [self.beep(volts[0], hertz, own); 2],
            Way::Part(Sort::Either { hertz, volts: own }) => {
                if (volts[0] - self.moved.1).abs() > 0.1 * own {
                    self.moved = (now, volts[0]);
                }
                let tone = self.band.next(quick[0]) + 0.15 * quick[0];
                let is_still = now - self.moved.0 > STILL;
                let own_tone = self.beep(if is_still { volts[0] } else { 0.0 }, hertz, own);
                [tone / own * 2.0 * BUZZ + own_tone; 2]
            }
        };
        self.samples.push(sound.map(|v| v as f32));
    }

    /// The tone that it makes by itself.
    fn beep(&mut self, volts: f64, hertz: f64, own: f64) -> f64 {
        let part = volts / own;
        self.is_beeping = part > BEGINS;
        let goal = if self.is_beeping { part.min(1.5) } else { 0.0 };
        // It starts and stops within a few milliseconds.
        self.level += (goal - self.level) * STEP / 2e-3;
        self.turn = (self.turn + hertz * STEP).fract();
        let wave = |n: f64| (self.turn * n * TAU).sin() / n;
        self.level * BUZZ * (wave(1.0) + wave(2.0) * 0.6 + wave(3.0))
    }

    fn hertz(&self) -> Option<f64> {
        let own = |hertz: f64| (self.level > 0.05).then_some(hertz);
        let heard = self.ear.hertz(self.done as f64 * STEP);
        match self.way {
            Way::Part(Sort::Beeper { hertz, .. }) => own(hertz),
            Way::Part(Sort::Either { hertz, .. }) => own(hertz).or(heard),
            _ => heard,
        }
    }

    pub fn heard(&mut self) -> Heard {
        let name = match self.way {
            Way::Line => "Line out",
            Way::Part(Sort::Loudspeaker { .. }) => "Loudspeaker",
            Way::Part(_) => "Buzzer",
        };
        let volts = match self.way {
            Way::Part(Sort::Beeper { .. }) => self.last.1,
            _ => self.ear.volts(),
        };
        let samples = std::mem::take(&mut self.samples);
        Heard { part: self.part, name, volts, hertz: self.hertz(), samples }
    }
}

/// The loudspeaker at the outputs of a chip, by what it resists. If there is only a plug, one of 8 Ω
/// is taken to be in it. None if nothing hangs there.
pub(super) fn hanging(view: &View, own: u32, outputs: [PadRef; 2]) -> Option<(u32, f64)> {
    // Through all that such a current just passes.
    let reach = |from: PadRef| {
        let mut nets = vec![view.net(from)];
        let mut k = 0;
        while let Some(&net) = nets.get(k) {
            k += 1;
            for &r in view.on(net) {
                let passes = match view.part_kind(r.part) {
                    Kind::Ferrite | Kind::Inductor | Kind::NetTie | Kind::Fuse => true,
                    Kind::Resistor => {
                        crate::stand::ohms(view.footprint(r.part).value()).is_some_and(|o| o < 1.0)
                    }
                    _ => false,
                };
                let next = passes.then(|| view.roles.other_side(r)).flatten().map(|o| view.net(o));
                if let Some(net) = next.filter(|n| *n != NetId::NONE && !nets.contains(n)) {
                    nets.push(net);
                }
            }
        }
        nets
    };
    let [a, b] = outputs.map(reach);
    let parts = |nets: &[NetId]| -> Vec<u32> {
        nets.iter().flat_map(|n| view.on(*n)).map(|r| r.part).filter(|p| *p != own).collect()
    };
    let (first, second) = (parts(&a), parts(&b));
    let both = || first.iter().copied().filter(|p| second.contains(p) && !view.is_absent(*p));
    let known = both().find_map(|p| match sounder::of(view, p)?.sort {
        Sort::Loudspeaker { ohms } => Some((p, ohms)),
        _ => None,
    });
    let is_plug = |p: &u32| matches!(view.part_kind(*p), Kind::Connector);
    known.or_else(|| Some((both().find(is_plug)?, 8.0)))
}

/// Gives the voices of chips what they have made.
pub(super) fn listen(voices: &mut [Voice], devices: &mut [Device], now: f64) {
    for voice in voices {
        if let From::Chip(k) = voice.from {
            voice.take(now, &mut *devices[k].act);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn power(samples: &[[f32; 2]]) -> f64 {
        let sum: f64 = samples.iter().map(|s| f64::from(s[0]).powi(2)).sum();
        sum / samples.len() as f64
    }

    fn heard(way: Way, wave: impl Fn(f64) -> f64, seconds: f64) -> Heard {
        let mut voice = Voice::new(0, From::Circuit([0, 0]), way);
        let mut t = 0.0;
        while t < seconds {
            t += 3.7e-6;
            voice.follow(t, wave(t));
        }
        voice.heard()
    }

    #[test]
    fn a_loudspeaker_plays_what_comes() {
        let own = heard(Way::Part(Sort::Loudspeaker { ohms: 8.0 }), |t| 2.0 * (TAU * 1000.0 * t).sin() + 1.0, 0.5);
        assert_eq!(own.samples.len(), 24_000);
        assert!((own.hertz.unwrap() - 1000.0).abs() < 3.0, "{:?}", own.hertz);
        assert!((own.volts - 2f64.sqrt()).abs() < 0.05, "{}", own.volts);
        // A quarter of a watt.
        let watts = power(&own.samples[4800..]) / WATT.powi(2);
        assert!((watts - 0.25).abs() < 0.01, "{watts}");
    }

    #[test]
    fn a_buzzer_is_loudest_at_its_own_tone() {
        let way = Way::Part(Sort::Buzzer { hertz: 2700.0, volts: 5.0 });
        let square = |hertz: f64| move |t: f64| if (t * hertz).fract() < 0.5 { 5.0 } else { 0.0 };
        let loud = |hertz: f64| power(&heard(way, square(hertz), 0.3).samples[4800..]);
        assert!(loud(2700.0) > 4.0 * loud(500.0) && loud(2700.0) > 4.0 * loud(9000.0));
        assert!(heard(way, |_| 5.0, 0.3).samples[9600..].iter().all(|s| s[0].abs() < 1e-3));
    }

    #[test]
    fn one_with_its_own_tone_needs_its_voltage_only() {
        let sort = Sort::Beeper { hertz: 2300.0, volts: 5.0 };
        let own = heard(Way::Part(sort), |t| if t < 0.1 { 0.0 } else { 5.0 }, 0.3);
        assert_eq!(own.hertz, Some(2300.0));
        assert!(power(&own.samples[..4700]) < 1e-9 && power(&own.samples[6000..]) > 0.02);
        assert_eq!(heard(Way::Part(sort), |_| -5.0, 0.1).hertz, None);
        let either = Way::Part(Sort::Either { hertz: 2300.0, volts: 5.0 });
        assert_eq!(heard(either, |_| 5.0, 0.3).hertz, Some(2300.0));
        let square = |t: f64| if (t * 440.0).fract() < 0.5 { 5.0 } else { 0.0 };
        assert!((heard(either, square, 0.3).hertz.unwrap() - 440.0).abs() < 3.0);
    }

    /// Numbers at one rate come out at another as the same tone, with nearly nothing else.
    #[test]
    fn numbers_of_another_rate_stay_the_same_tone() {
        #[derive(Clone, Debug)]
        struct Own(Vec<(f64, [f32; 2])>);
        impl Act for Own {
            fn copy(&self) -> Box<dyn Act> {
                Box::new(self.clone())
            }
            fn power(&mut self, _: f64, _: bool, _: &mut Vec<ecad_chips::Change>) {}
            fn edge(&mut self, _: f64, _: usize, _: bool, _: &mut Vec<ecad_chips::Change>) {}
            fn sound(&mut self) -> Vec<(f64, [f32; 2])> {
                std::mem::take(&mut self.0)
            }
        }
        let of = |t: f64| (TAU * 1000.0 * t).sin();
        let mut voice = Voice::new(0, From::Chip(0), Way::Line);
        for k in 0..60 {
            let from = f64::from(k) * 0.005;
            let numbers = (0..221).map(|i| from + f64::from(i) / 44_100.0).filter(|t| *t < from + 0.004_999);
            let mut own = Own(numbers.map(|t| (t, [of(t) as f32, 0.0])).collect());
            voice.take(from + 0.005, &mut own);
        }
        let own = voice.heard();
        assert!((own.hertz.unwrap() - 1000.0).abs() < 3.0);
        // Compared with the tone itself, behind the same slow part.
        let wave = |k: usize| of(k as f64 * STEP - LATE);
        let all = 9600..14_300;
        let [mut a, mut b] = [0.0; 2];
        for k in all.clone() {
            let turned = (TAU * 1000.0 * (k as f64 * STEP - LATE)).cos();
            a += 2.0 * f64::from(own.samples[k][0]) * wave(k) / all.len() as f64;
            b += 2.0 * f64::from(own.samples[k][0]) * turned / all.len() as f64;
        }
        assert!((a.hypot(b) / VOLT - 1.0).abs() < 0.01, "{a} {b}");
        let rest: f64 = all.clone().map(|k| {
            let turned = (TAU * 1000.0 * (k as f64 * STEP - LATE)).cos();
            (f64::from(own.samples[k][0]) - a * wave(k) - b * turned).powi(2)
        }).sum();
        let share = (rest / all.len() as f64).sqrt() / (a.hypot(b) / 2f64.sqrt());
        assert!(share < 0.003, "{share}");
    }
}
