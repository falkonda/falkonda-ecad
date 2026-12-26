//! SPI, as a chip that is selected sees it, edge by edge.

use crate::{Change, Drive, Talk};

/// How long after the clock such a chip changes its data, in seconds.
const LATE: f64 = 8e-9;

/// What a chip does with the bytes that it gets.
pub trait Swaps {
    /// It was selected.
    fn begins(&mut self, _now: f64) {}

    /// Takes a byte, and gives the one that goes out with the next one. None if it leaves the line
    /// alone.
    fn swaps(&mut self, now: f64, byte: u8) -> Option<u8>;

    /// It isn't selected any longer. `bits`: those of a byte that was cut off.
    fn ends(&mut self, _now: f64, _bits: u8) {}
}

/// Where it is in a byte. It takes a bit when the clock rises and changes its own when the clock
/// falls, as most chips do. That fits the modes 0 and 3.
#[derive(Clone, Copy, Debug, Default)]
pub struct Bus {
    clock: bool,
    data: bool,
    is_selected: bool,
    bits: u8,
    byte: u8,
    gives: Option<u8>,
    /// The same, before the first of its bits went out.
    whole: Option<u8>,
}

impl Bus {
    /// Whether it can take whole bytes now, and whether it would answer them. `answers`: whether the
    /// chip answers what may come now.
    pub fn talk(&self, answers: bool) -> Talk {
        match () {
            () if !self.is_selected => Talk::Deaf,
            () if self.bits != 0 => Talk::Edges,
            () if answers || self.gives.is_some() => Talk::Answers,
            () => Talk::Listens,
        }
    }

    /// Takes whole bytes that begin now, each bit lasting so many seconds. What it gives to each is put
    /// in `answers`, and what its pin does behind the last one in `out`.
    #[allow(clippy::too_many_arguments)]
    pub fn bytes(
        &mut self,
        now: f64,
        bit: f64,
        bytes: &[u8],
        answers: &mut [Option<u8>],
        pin: Option<usize>,
        chip: &mut impl Swaps,
        out: &mut Vec<Change>,
    ) {
        if !self.is_selected {
            return;
        }
        let had = self.gives.is_some();
        let mut end = now;
        for (byte, answer) in bytes.iter().zip(answers) {
            *answer = self.whole.or(*answer);
            end += 8.0 * bit;
            self.gives = chip.swaps(end, *byte);
            self.whole = self.gives;
        }
        let Some(pin) = pin else { return };
        let after = end - now + LATE;
        match &mut self.gives {
            None if had => out.push(Change { pin, to: Drive::Off, after }),
            // The clock rests low, so it has fallen behind the last bit.
            Some(gives) if !self.clock => {
                out.push(Change { pin, to: Drive::of(*gives & 0x80 != 0), after });
                *gives <<= 1;
            }
            _ => {}
        }
    }

    pub fn is_selected(&self) -> bool {
        self.is_selected
    }

    pub fn data(&mut self, is_high: bool) {
        self.data = is_high;
    }

    /// Forgets the part of a byte that it had.
    pub fn restart(&mut self) {
        (self.bits, self.byte) = (0, 0);
    }

    /// `pin` is that of the data that it gives, if it has one.
    pub fn select(
        &mut self,
        now: f64,
        is_on: bool,
        pin: Option<usize>,
        chip: &mut impl Swaps,
        out: &mut Vec<Change>,
    ) {
        if self.is_selected == is_on {
            return;
        }
        self.is_selected = is_on;
        match is_on {
            true => chip.begins(now),
            false => chip.ends(now, self.bits),
        }
        self.whole = None;
        if self.gives.take().is_some()
            && let Some(pin) = pin
        {
            out.push(Change { pin, to: Drive::Off, after: LATE });
        }
        (self.bits, self.byte) = (0, 0);
    }

    pub fn clock(
        &mut self,
        now: f64,
        is_high: bool,
        pin: Option<usize>,
        chip: &mut impl Swaps,
        out: &mut Vec<Change>,
    ) {
        if self.clock == is_high {
            return;
        }
        self.clock = is_high;
        if !self.is_selected {
            return;
        }
        if is_high {
            self.byte = self.byte << 1 | u8::from(self.data);
            self.bits += 1;
            if self.bits == 8 {
                let had = self.gives.is_some();
                self.gives = chip.swaps(now, self.byte);
                self.whole = self.gives;
                (self.bits, self.byte) = (0, 0);
                if had
                    && self.gives.is_none()
                    && let Some(pin) = pin
                {
                    out.push(Change { pin, to: Drive::Off, after: LATE });
                }
            }
        } else if let (Some(gives), Some(pin)) = (&mut self.gives, pin) {
            out.push(Change { pin, to: Drive::of(*gives & 0x80 != 0), after: LATE });
            *gives <<= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gives back each byte with its bits turned over, and nothing after a zero.
    struct Mirror;

    impl Swaps for Mirror {
        fn swaps(&mut self, _now: f64, byte: u8) -> Option<u8> {
            (byte != 0).then_some(!byte)
        }
    }

    /// Clocks bytes through one by one, and gives what stood on the line when the clock rose.
    fn by_edges(
        bus: &mut Bus,
        line: &mut Drive,
        bytes: &[u8],
        rests_high: bool,
    ) -> Vec<Option<u8>> {
        let mut each = |bus: &mut Bus, is_high: bool| {
            let mut out = Vec::new();
            bus.clock(0.0, is_high, Some(0), &mut Mirror, &mut out);
            let seen = *line;
            *line = out.last().map_or(seen, |c| c.to);
            seen
        };
        let one = |byte: &u8| {
            let mut got = Some(0);
            for k in (0..8).rev() {
                if rests_high {
                    each(bus, false);
                }
                bus.data(byte >> k & 1 != 0);
                let seen = each(bus, true);
                got = got
                    .filter(|_| seen != Drive::Off)
                    .map(|g| g << 1 | u8::from(seen == Drive::High));
                if !rests_high {
                    each(bus, false);
                }
            }
            got
        };
        bytes.iter().map(one).collect()
    }

    #[test]
    fn whole_bytes_do_what_edges_do() {
        for rests_high in [false, true] {
            let start = || {
                let mut bus = Bus { clock: rests_high, ..Bus::default() };
                bus.select(0.0, true, Some(0), &mut Mirror, &mut Vec::new());
                bus
            };
            let (first, then) = ([0x12, 0xF0, 0, 0x55], [0x81, 7]);
            let (mut bus, mut line) = (start(), Drive::Off);
            let mut edges = by_edges(&mut bus, &mut line, &first, rests_high);
            edges.extend(by_edges(&mut bus, &mut line, &then, rests_high));
            assert_eq!(edges, [None, Some(0xED), Some(0x0F), None, Some(0xAA), Some(0x7E)]);
            let mut bus = start();
            let mut answers = vec![None; 6];
            for (bytes, from) in [(&first[..], 0), (&then[..], 4)] {
                let place = &mut answers[from..from + bytes.len()];
                bus.bytes(0.0, 1e-7, bytes, place, Some(0), &mut Mirror, &mut Vec::new());
            }
            assert_eq!(answers, edges);
        }
    }
}
