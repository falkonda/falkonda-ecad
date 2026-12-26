//! Chips that turn numbers into sound: amplifiers and converters behind a clock, a wire for the side
//! and one for the data (I²S). What they give is kept as voltages, for loudspeakers to play.

use super::{Act, Change, Drive, Frames, Model, PLAIN, Talk, Tie};
use std::collections::VecDeque;

pub(super) const MODELS: &[Model] = &[
    Model {
        names: &["MAX98357"],
        pins: &[
            "BCLK|BCK", "LRCLK|LRC|LRCK|WS", "DIN", "SD_MODE|SD|~{SD_MODE}|~{SD}|SHDN|~{SHDN}|SD/MODE",
            "GAIN_SLOT|GAIN", "OUTP|OUT+|SPK+", "OUTN|OUT-|SPK-",
        ],
        numbers: &[(16, &[16, 14, 1, 4, 2, 9, 10]), (17, &[16, 14, 1, 4, 2, 9, 10])],
        listens: &[0, 1, 2, 3, 4],
        sets: &[5, 6],
        ties: &[
            Tie { pin: 3, up: f64::INFINITY, down: 1e5, up_on_board: 1e6 },
            // Not told by its sheet. With these, each of its five ways gives a voltage of its own.
            Tie { pin: 4, up: 1e5, down: 1e5, up_on_board: 1e5 },
        ],
        least: 2.5,
        // Fixed levels, that of a supply of 3.3 V.
        sees: (0.4, 0.2),
        needs: 3,
        ohms: RESISTS / 2.0,
        lacks: "more than two places in a frame (TDM) are missing",
        loads: true,
        make: |name| Box::new(Amplifier::new(name)),
        ..PLAIN
    },
    Model {
        names: &["PCM5102", "PCM5101", "PCM5100"],
        pins: &[
            "BCK|BCLK", "LRCK|LCK|LRCLK|WS", "DIN|DATA", "XSMT|~{XSMT}|XMT", "FMT", "OUTL|LOUT|LROUT", "OUTR|ROUT",
        ],
        numbers: &[(20, &[13, 15, 14, 17, 16, 6, 7])],
        listens: &[0, 1, 2, 3, 4, 5, 6],
        least: 2.7,
        needs: 3,
        lacks: "what its outputs give is played as it is, and isn't seen by a probe or by what follows",
        make: |_| Box::new(Converter { most: 2.1 * std::f32::consts::SQRT_2, ..Converter::default() }),
        ..PLAIN
    },
    Model {
        names: &["UDA1334"],
        pins: &["BCK|BCLK", "WS|LRCK|WSEL", "DATAI|DIN", "MUTE", "SFOR1|SF1", "VOUTL|LOUT|OUTL", "VOUTR|ROUT|OUTR"],
        numbers: &[(16, &[1, 2, 3, 8, 7, 14, 16])],
        listens: &[0, 1, 2, 3, 4, 5, 6],
        least: 1.8,
        needs: 3,
        lacks: "what its outputs give is played as it is, and isn't seen by a probe or by what follows",
        make: |_| Box::new(Converter { most: 0.9 * std::f32::consts::SQRT_2, mutes_high: true, ..Converter::default() }),
        ..PLAIN
    },
];

/// What both transistors of the output resist that the current goes through. With it a tone that is
/// cut by a tenth gives the 3.2 W into 4 Ω and 1.8 W into 8 Ω of the sheet, at 5 V.
const RESISTS: f64 = 0.5;
/// How often it looks at the voltages of its pins, and works out its current, in seconds.
const LOOKS: f64 = 0.01;

/// Takes the bits.
#[derive(Clone, Copy, Debug)]
struct Line {
    /// Each number begins one clock after the side has changed, with the left one while it is low.
    /// Else it begins at once, with the left one while it is high.
    is_late: bool,
    levels: [bool; 3],
    /// The side at the last clock, and that of the number that comes in.
    side: bool,
    own: bool,
    word: u32,
    count: u32,
    first: Option<(f64, u32, f32)>,
    /// The last bit of the number before.
    left: bool,
}

/// One number for each side, at a moment.
#[derive(Clone, Copy, Debug)]
struct Pair {
    at: f64,
    both: [f32; 2],
    /// Seconds and clocks of the whole frame.
    frame: f64,
    clocks: u32,
}

impl Line {
    fn new() -> Line {
        Line {
            is_late: true,
            levels: [false; 3],
            side: false,
            own: false,
            word: 0,
            count: 0,
            first: None,
            left: false,
        }
    }

    fn number(word: u32) -> f32 {
        (f64::from(word.cast_signed()) / f64::from(1u32 << 31)) as f32
    }

    /// Whether numbers that come while the side has this level are for the left.
    fn is_left(&self, side: bool) -> bool {
        side != self.is_late
    }

    fn edge(&mut self, now: f64, pin: usize, is_high: bool) -> Option<Pair> {
        let was = std::mem::replace(&mut self.levels[pin], is_high);
        if pin != 0 || was || !is_high {
            return None;
        }
        let [_, side, data] = self.levels;
        let new = if self.is_late { std::mem::replace(&mut self.side, side) } else { side };
        let mut pair = None;
        if new != self.own {
            let done = (Line::number(self.word), self.count);
            match self.first {
                Some((begun, clocks, left)) if !self.is_left(self.own) => {
                    let clocks = clocks + done.1;
                    pair = Some(Pair { at: now, both: [left, done.0], frame: now - begun, clocks });
                    self.first = None;
                }
                _ if self.is_left(self.own) => {
                    self.first = self.first.map(|f| (f.0, done.1, done.0));
                }
                _ => {}
            }
            if self.is_left(new) {
                self.first = Some((now, 0, 0.0));
            }
            (self.own, self.word, self.count) = (new, 0, 0);
        }
        if self.count < 32 {
            self.word |= u32::from(data) << (31 - self.count);
        }
        self.count += 1;
        pair
    }

    /// Whole frames of two numbers.
    fn frames(&mut self, now: f64, all: &Frames) -> Vec<Pair> {
        let last = 32 - all.room;
        let mut own = |word: u32| {
            let before = std::mem::replace(&mut self.left, word >> last & 1 == 1);
            match (self.is_late, all.is_late) {
                (true, false) => word << 1,
                (false, true) => word >> 1 | u32::from(before) << 31,
                _ => word,
            }
        };
        let words: Vec<f32> = all.words.iter().map(|w| Line::number(own(*w))).collect();
        let is_straight = all.is_left_first == self.is_late;
        let of = |(k, w): (usize, &[f32])| Pair {
            at: now + (k + 1) as f64 * all.frame,
            both: if is_straight { [w[0], w[1]] } else { [w[1], w[0]] },
            frame: all.frame,
            clocks: 2 * all.room,
        };
        words.chunks_exact(2).enumerate().map(of).collect()
    }
}

/// Which side an amplifier plays.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum Side {
    #[default]
    None,
    Left,
    Right,
    Both,
}

/// The MAX98357A and B.
#[derive(Clone, Debug)]
struct Amplifier {
    line: Line,
    is_on: bool,
    used: [bool; 7],
    is_board: bool,
    side: Side,
    /// The voltage at its outputs for the largest number, and its supply.
    most: f64,
    supply: f64,
    /// What hangs at its outputs, in ohms.
    ohms: f64,
    look: f64,
    /// The sum of the squares of the voltages since the last look, and how many.
    sum: (f64, u32),
    /// Whether clocks came since the last look, and what it takes, in amperes.
    is_clocked: bool,
    amps: f64,
    sound: Vec<(f64, [f32; 2])>,
    /// What its outputs do next, if somebody looks at them.
    is_seen: bool,
    next: VecDeque<(f64, f32)>,
    warns: Option<&'static str>,
}

impl Amplifier {
    fn new(name: &str) -> Amplifier {
        let is_late = !name.to_uppercase().contains("MAX98357B");
        Amplifier {
            line: Line { is_late, ..Line::new() },
            is_on: false,
            used: [true; 7],
            is_board: false,
            side: Side::None,
            most: 0.0,
            supply: 0.0,
            ohms: f64::INFINITY,
            look: f64::INFINITY,
            sum: (0.0, 0),
            is_clocked: false,
            amps: 0.0,
            sound: Vec::new(),
            is_seen: false,
            next: VecDeque::new(),
            warns: None,
        }
    }

    fn take(&mut self, now: f64, pair: Pair) {
        self.is_clocked = true;
        if self.look.is_infinite() {
            self.look = now;
        }
        let rate = 1.0 / pair.frame;
        // By its sheet it works at these only, though many use it at others as well.
        const RATES: [f64; 7] = [8e3, 16e3, 32e3, 44.1e3, 48e3, 88.2e3, 96e3];
        if ![32, 48, 64].contains(&pair.clocks) {
            self.warns = Some("gets other than 32, 48 or 64 clocks for each frame of its sound, so it stays silent");
            return;
        }
        let is_known = RATES.iter().any(|r| (rate / r - 1.0).abs() < 0.03);
        self.warns = (!is_known).then_some(
            "gets sound at a rate that its data sheet doesn't promise (8, 16, 32, 44.1, 48, 88.2 and 96 kHz)",
        );
        let [left, right] = pair.both;
        let own = match self.side {
            Side::None => return,
            Side::Left => left,
            Side::Right => right,
            Side::Both => (left + right) / 2.0,
        };
        let most = self.supply * self.share();
        let volts = (f64::from(own) * self.most).clamp(-most, most);
        self.sum = (self.sum.0 + volts * volts, self.sum.1 + 1);
        self.sound.push((pair.at, [volts as f32; 2]));
        if self.is_seen {
            self.next.push_back((pair.at, volts as f32));
        }
    }

    /// The part of the supply that gets to the loudspeaker at most.
    fn share(&self) -> f64 {
        if self.ohms.is_finite() { self.ohms / (self.ohms + RESISTS) } else { 1.0 }
    }

    /// Both outputs are at half the supply on average, and one goes up as much as the other goes down.
    fn outputs(&self, volts: f64, out: &mut Vec<Change>) {
        let half = volts / self.share() / self.supply.max(0.1) / 2.0;
        for (pin, part) in [(5, 0.5 + half), (6, 0.5 - half)] {
            let to = match self.side {
                Side::None => Drive::Off,
                _ => Drive::Share((part.clamp(0.0, 1.0) * 65535.0).round() as u16),
            };
            out.push(Change { pin, to, after: 0.0 });
        }
    }
}

impl Act for Amplifier {
    fn copy(&self) -> Box<dyn Act> {
        Box::new(self.clone())
    }

    fn power(&mut self, _now: f64, is_on: bool, out: &mut Vec<Change>) {
        let fresh = Amplifier {
            line: Line { is_late: self.line.is_late, ..Line::new() },
            is_on,
            sound: std::mem::take(&mut self.sound),
            ..Amplifier::new("")
        };
        let old = std::mem::replace(self, fresh);
        (self.used, self.is_board, self.ohms, self.is_seen) = (old.used, old.is_board, old.ohms, old.is_seen);
        self.outputs(0.0, out);
    }

    fn edge(&mut self, now: f64, pin: usize, is_high: bool, _: &mut Vec<Change>) {
        if pin < 3 && self.is_on && let Some(pair) = self.line.edge(now, pin, is_high) {
            self.take(now, pair);
        }
    }

    fn listens(&self, clock: usize, side: usize, data: usize) -> Talk {
        if [clock, side, data] == [0, 1, 2] { Talk::Listens } else { Talk::Edges }
    }

    fn frames(&mut self, now: f64, all: &Frames, _: &mut Vec<Change>) {
        if self.is_on {
            for pair in self.line.frames(now, all) {
                self.take(now, pair);
            }
        }
    }

    fn wires(&mut self, used: &[bool]) {
        self.used.copy_from_slice(used);
    }

    fn mounted(&mut self, is_board: bool) {
        self.is_board = is_board;
    }

    fn hangs(&mut self, ohms: f64) {
        self.ohms = ohms;
    }

    fn is_watched(&mut self, is_seen: bool) {
        self.is_seen = is_seen;
        self.next.clear();
    }

    fn due(&self) -> f64 {
        self.next.front().map_or(self.look, |n| n.0.min(self.look))
    }

    fn asks(&self) -> bool {
        self.look <= self.due()
    }

    fn hears(&mut self, now: f64, volts: &[f64]) {
        if self.look > now {
            return;
        }
        self.supply = volts[7];
        // By its sheet: off below 0.16 V, both sides below 0.77 V, the right one below 1.4 V.
        self.side = match volts[3] {
            _ if !self.is_clocked => Side::None,
            _ if !self.used[3] => if self.is_board { Side::Both } else { Side::None },
            v if v < 0.16 => Side::None,
            v if v < 0.77 => Side::Both,
            v if v < 1.4 => Side::Right,
            _ => Side::Left,
        };
        // Joined to the supply, to it by 100 kΩ, open, to ground by 100 kΩ, and to ground.
        let gain = match volts[4] / self.supply.max(0.1) {
            _ if !self.used[4] => 9.0,
            v if v > 0.83 => 6.0,
            v if v > 0.58 => 3.0,
            v if v > 0.42 => 9.0,
            v if v > 0.17 => 15.0,
            _ => 12.0,
        };
        // The largest number is that of a tone of 2.1 dBV and the gain.
        self.most = 10f64.powf((2.1 + gain) / 20.0) * std::f64::consts::SQRT_2;
    }

    fn wake(&mut self, now: f64, out: &mut Vec<Change>) {
        while let Some((_, volts)) = self.next.pop_front_if(|n| n.0 <= now) {
            self.outputs(f64::from(volts), out);
        }
        if self.look > now {
            return;
        }
        let watts = if self.sum.1 == 0 { 0.0 } else { self.sum.0 / f64::from(self.sum.1) / self.ohms };
        self.sum = (0.0, 0);
        // At rest, without a clock, and switched off.
        let rest = if self.side != Side::None { 2.4e-3 } else if self.is_clocked { 0.6e-6 } else { 0.34e-3 };
        self.amps = rest + watts / 0.92 / self.supply.max(1.0);
        self.look = if self.is_clocked { now + LOOKS } else { f64::INFINITY };
        self.is_clocked = false;
        if self.next.is_empty() {
            self.outputs(0.0, out);
        }
    }

    fn amps(&self, _now: f64) -> f64 {
        self.amps
    }

    fn voices(&self) -> usize {
        1
    }

    fn sound(&mut self) -> Vec<(f64, [f32; 2])> {
        std::mem::take(&mut self.sound)
    }

    fn warns(&self) -> Option<&'static str> {
        self.warns
    }
}

/// Two voltages for an amplifier or headphones.
#[derive(Clone, Debug)]
struct Converter {
    line: Line,
    /// The voltage for the largest number.
    most: f32,
    mutes_high: bool,
    is_on: bool,
    is_mute: bool,
    used: bool,
    sound: Vec<(f64, [f32; 2])>,
}

impl Default for Converter {
    fn default() -> Self {
        Converter {
            line: Line::new(),
            most: 1.0,
            mutes_high: false,
            is_on: false,
            is_mute: false,
            used: true,
            sound: Vec::new(),
        }
    }
}

impl Converter {
    fn take(&mut self, pair: Pair) {
        let most = if self.is_mute { 0.0 } else { self.most };
        self.sound.push((pair.at, pair.both.map(|v| v * most)));
    }
}

impl Act for Converter {
    fn copy(&self) -> Box<dyn Act> {
        Box::new(self.clone())
    }

    fn power(&mut self, _now: f64, is_on: bool, _: &mut Vec<Change>) {
        self.is_on = is_on;
        self.line = Line::new();
        self.is_mute = self.used && !self.mutes_high;
    }

    fn edge(&mut self, now: f64, pin: usize, is_high: bool, _: &mut Vec<Change>) {
        match pin {
            0..3 if self.is_on => {
                if let Some(pair) = self.line.edge(now, pin, is_high) {
                    self.take(pair);
                }
            }
            3 => self.is_mute = is_high == self.mutes_high,
            // High: the numbers begin at once.
            4 => self.line.is_late = !is_high,
            _ => {}
        }
    }

    fn listens(&self, clock: usize, side: usize, data: usize) -> Talk {
        if [clock, side, data] == [0, 1, 2] { Talk::Listens } else { Talk::Edges }
    }

    fn frames(&mut self, now: f64, all: &Frames, _: &mut Vec<Change>) {
        if self.is_on {
            self.line.frames(now, all).into_iter().for_each(|p| self.take(p));
        }
    }

    fn wires(&mut self, used: &[bool]) {
        self.used = used[3];
    }

    fn voices(&self) -> usize {
        2
    }

    fn sound(&mut self) -> Vec<(f64, [f32; 2])> {
        std::mem::take(&mut self.sound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f64 = 1.0 / 48_000.0;

    /// An amplifier with its supply of 5 V, with these voltages at the pins for the side and the gain.
    fn amplifier(side: f64, gain: f64, ohms: f64) -> Box<dyn Act> {
        let mut act = (super::super::find("MAX98357A").unwrap().make)("MAX98357A");
        let mut out = Vec::new();
        act.hangs(ohms);
        act.power(0.0, true, &mut out);
        act.frames(0.0, &frames(&[0, 0]), &mut out);
        act.hears(0.0, &[0.0, 0.0, 0.0, side, gain, 0.0, 0.0, 5.0]);
        act.wake(0.0, &mut out);
        act.sound();
        act
    }

    fn frames(words: &[u32]) -> Frames<'_> {
        Frames { words, slots: 2, room: 16, is_late: true, is_left_first: true, frame: FRAME }
    }

    #[test]
    fn whole_frames_are_the_same_as_bits() {
        let words: [u32; 8] = [5, 6, 0x1234_0000, 0x8001_0000, 0x7FFF_0000, 0xFFFF_0000, 0, 0];
        let mut line = Line::new();
        let whole = line.frames(0.0, &frames(&words));
        assert_eq!(whole[1].both, [0x1234 as f32 / 32768.0, -32767.0 / 32768.0]);
        let mut line = Line::new();
        let bits = words.iter().flat_map(|w| (0..16).map(move |k| w >> (31 - k) & 1 == 1));
        // The side changes one clock before each number. When the first one began can't be seen.
        let mut got = Vec::new();
        for (k, bit) in bits.enumerate() {
            let now = k as f64 * FRAME / 32.0;
            line.edge(now, 0, false);
            line.edge(now, 1, (k + 1) / 16 % 2 == 1);
            line.edge(now, 2, bit);
            got.extend(line.edge(now, 0, true));
        }
        let both = |all: &[Pair]| all[..2].iter().map(|p| p.both).collect::<Vec<_>>();
        assert_eq!(both(&got), both(&whole[1..]));
        assert_eq!(got[1].clocks, 32);
        assert!((got[1].frame / FRAME - 1.0).abs() < 1e-6);
    }

    #[test]
    fn plays_the_side_and_the_gain_that_its_pins_say() {
        // 2.1 dBV and the gain, as the sheet has it. A half on the left, a quarter on the right.
        let sine = |gain: f64| 10f64.powf((2.1 + gain) / 20.0) * 2f64.sqrt();
        for (side, gain, part, db) in [
            (3.3, 2.5, 0.5, 9.0),
            (1.0, 2.5, 0.25, 9.0),
            (0.45, 2.5, 0.375, 9.0),
            (3.3, 5.0, 0.5, 6.0),
            (3.3, 3.33, 0.5, 3.0),
            (0.45, 0.0, 0.375, 12.0),
        ] {
            let mut act = amplifier(side, gain, 8.0);
            act.frames(0.0, &frames(&[0x4000_0000, 0x2000_0000]), &mut Vec::new());
            let own = f64::from(act.sound()[0].1[0]);
            assert!((own / (part * sine(db)) - 1.0).abs() < 1e-3, "{own} {side} {gain}");
        }
        let mut act = amplifier(0.0, 2.5, 8.0);
        act.frames(0.0, &frames(&[0x4000_0000, 0x2000_0000]), &mut Vec::new());
        assert!(act.sound().is_empty());
    }

    /// 3.2 W into 4 Ω and 1.8 W into 8 Ω at 5 V, with a tenth of distortion.
    #[test]
    fn gives_as_much_as_its_sheet_says() {
        for (ohms, watts) in [(4.0, 3.2), (8.0, 1.8)] {
            // A tone that is cut so far that a tenth of it is distortion is 1.25 times as strong.
            let mut act = amplifier(3.3, 0.0, ohms);
            let wave = |k: usize| (f64::from(k as u32) / 48.0 * std::f64::consts::TAU).sin();
            let cut = 1.25 * 5.0 * ohms / (ohms + RESISTS) / (10f64.powf(14.1 / 20.0) * 2f64.sqrt());
            let number = |k: usize| ((wave(k) * cut).clamp(-1.0, 1.0) * f64::from(i32::MAX)) as i32 as u32;
            let words: Vec<u32> = (0..480).flat_map(|k| [number(k), 0]).collect();
            act.frames(0.0, &frames(&words), &mut Vec::new());
            let sum: f64 = act.sound().iter().map(|s| f64::from(s.1[0]).powi(2)).sum();
            let own = sum / 480.0 / ohms;
            assert!((own / watts - 1.0).abs() < 0.08, "{own} W into {ohms}");
            act.hears(0.01, &[0.0, 0.0, 0.0, 3.3, 0.0, 0.0, 0.0, 5.0]);
            act.wake(0.01, &mut Vec::new());
            assert!((act.amps(0.0) * 5.0 * 0.92 / own - 1.0).abs() < 0.02, "{}", act.amps(0.0));
        }
    }

    #[test]
    fn says_what_it_is_not_made_for() {
        let mut act = amplifier(3.3, 2.5, 8.0);
        let own = Frames { frame: 1.0 / 22_050.0, ..frames(&[0, 0]) };
        act.frames(0.0, &own, &mut Vec::new());
        assert!(act.warns().unwrap().contains("rate"));
        act.frames(0.0, &Frames { room: 8, ..own }, &mut Vec::new());
        assert!(act.warns().unwrap().contains("clocks"));
        act.frames(0.0, &frames(&[0, 0]), &mut Vec::new());
        assert_eq!(act.warns(), None);
    }
}
