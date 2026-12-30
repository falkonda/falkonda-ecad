//! A bus of two wires (I²C), as the one who gives the clock.

use std::collections::VecDeque;

const DEEP: usize = 16;

/// Bits of what a program can be told of.
mod sign {
    pub const EMPTY_READ: u32 = 1;
    pub const TOO_MANY: u32 = 1 << 1;
    pub const FULL: u32 = 1 << 2;
    pub const OVER: u32 = 1 << 3;
    pub const EMPTY: u32 = 1 << 4;
    pub const ABORT: u32 = 1 << 6;
    pub const ACTIVE: u32 = 1 << 8;
    pub const STOP: u32 = 1 << 9;
    pub const START: u32 = 1 << 10;
}

/// What the wires do now.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum At {
    Rest,
    /// The data went low, the clock follows.
    Start,
    /// Before it begins again: the data go up, then the clock, then the data go down.
    Again(u8),
    Low,
    High,
    /// It holds the clock, as nothing more is there to do.
    Holds,
    Stop(u8),
    /// The pause between a stop and the next start.
    Pause,
}

#[derive(Clone, Debug)]
pub(super) struct I2c {
    control: u32,
    pub target: u32,
    own: u32,
    counts: [u32; 4],
    listens: u32,
    raised: u32,
    levels: [u32; 2],
    enable: u32,
    hold: u32,
    source: u32,
    dma: [u32; 3],
    setup: u32,
    spikes: u32,
    out: VecDeque<u32>,
    into: VecDeque<u8>,
    at: At,
    turns: u64,
    /// What the data line does soon. It waits until everybody has seen the clock fall.
    later: Option<(u64, bool)>,
    /// The one it works on, and whether its address goes out now.
    order: Option<u32>,
    is_address: bool,
    /// The direction in which it has begun.
    reads: bool,
    shifts: u32,
    bit: u32,
    /// Whether the two wires are let go.
    pub data: bool,
    pub clock: bool,
    /// What is on them.
    pub data_in: bool,
    pub clock_in: bool,
    pub period: u64,
}

impl I2c {
    pub fn new(period: u64) -> I2c {
        I2c {
            control: 0x65,
            target: 0x55,
            own: 0x55,
            counts: [0x28, 0x2F, 6, 0xD],
            listens: 0x8FF,
            raised: 0,
            levels: [0; 2],
            enable: 0,
            hold: 1,
            source: 0,
            dma: [0; 3],
            setup: 0x64,
            spikes: 7,
            out: VecDeque::new(),
            into: VecDeque::new(),
            at: At::Rest,
            turns: u64::MAX,
            later: None,
            order: None,
            is_address: false,
            reads: false,
            shifts: 0,
            bit: 0,
            data: true,
            clock: true,
            data_in: true,
            clock_in: true,
            period,
        }
    }

    pub fn is_slave(&self) -> bool {
        self.enable & 1 != 0 && self.control & 0x41 == 0
    }

    /// Ticks of the high and of the low part of the clock, as section 4.3.14 has them.
    fn long(&self) -> [u64; 2] {
        let k = if self.control >> 1 & 3 == 1 { 0 } else { 2 };
        let high = self.counts[k] + self.spikes + 7;
        [u64::from(high) * self.period, u64::from(self.counts[k + 1] + 1) * self.period]
    }

    fn begin(&mut self, now: u64) {
        if self.enable & 1 == 0 || self.control & 1 == 0 || self.source != 0 {
            return;
        }
        match self.at {
            At::Rest if !self.out.is_empty() && self.data_in && self.clock_in => {
                self.data = false;
                self.at = At::Start;
                self.raised |= sign::START | sign::ACTIVE;
                self.take_order();
                self.address();
                self.turns = now + self.long()[0];
            }
            At::Holds if !self.out.is_empty() => self.go_on(now),
            _ => {}
        }
    }

    fn take_order(&mut self) {
        self.order = self.out.pop_front();
    }

    fn address(&mut self) {
        let reads = self.order.is_some_and(|o| o & 1 << 8 != 0);
        (self.is_address, self.reads) = (true, reads);
        self.shifts = (self.target & 0x7F) << 1 | u32::from(reads);
        self.bit = 0;
    }

    /// The next one of the orders, with the clock low.
    fn go_on(&mut self, now: u64) {
        self.take_order();
        let Some(order) = self.order else {
            self.at = At::Holds;
            self.turns = u64::MAX;
            return;
        };
        let [_, low] = self.long();
        self.turns = now + low;
        let reads = order & 1 << 8 != 0;
        if order & 1 << 10 != 0 || reads != self.reads {
            self.put(true, now);
            self.at = At::Again(0);
        } else {
            self.is_address = false;
            (self.shifts, self.bit) = (order & 0xFF, 0);
            self.put_bit(now);
            self.at = At::Low;
        }
    }

    /// Whether it only listens during this bit.
    fn listens_now(&self) -> bool {
        let gives = self.is_address || !self.reads;
        gives == (self.bit == 8)
    }

    fn put(&mut self, level: bool, now: u64) {
        let [_, low] = self.long();
        let hold = u64::from(self.hold & 0xFFFF) * self.period;
        self.later = Some((now + hold.min(low.saturating_sub(1)), level));
    }

    fn put_bit(&mut self, now: u64) {
        let level = match () {
            () if self.listens_now() => true,
            // It confirms what it read, but for the last one.
            () if self.bit == 8 => self.order.is_some_and(|o| o & 1 << 9 != 0),
            () => self.shifts >> (7 - self.bit) & 1 != 0,
        };
        self.put(level, now);
    }

    pub fn next(&self) -> u64 {
        self.later.map_or(self.turns, |l| l.0.min(self.turns))
    }

    fn fail(&mut self, why: u32) {
        self.source |= 1 << why | (self.out.len() as u32) << 23;
        self.raised |= sign::ABORT;
        self.out.clear();
        self.order = None;
    }

    fn stop(&mut self, now: u64) {
        self.put(false, now);
        self.at = At::Stop(0);
        self.turns = now + self.long()[1];
    }

    /// The board has other levels at the wires.
    pub fn hear(&mut self, data: bool, clock: bool, now: u64) {
        let old = (self.data_in, self.clock_in);
        (self.data_in, self.clock_in) = (data, clock);
        if old != (data, clock) {
            self.begin(now);
        }
        // Somebody held the clock down, so its high part begins only now.
        if clock && !old.1 && self.turns == u64::MAX && self.clock && !matches!(self.at, At::Rest | At::Holds) {
            self.turns = now + self.long()[0];
        }
    }

    /// Lets the clock go up, which others can hold off.
    fn lift(&mut self, at: At, now: u64) {
        self.clock = true;
        self.at = at;
        // The wire goes up slowly, and it waits for that.
        self.turns = if self.clock_in { now + self.long()[0] } else { u64::MAX };
    }

    pub fn look(&mut self, now: u64) {
        if let Some((_, level)) = self.later.take_if(|l| l.0 <= now) {
            self.data = level;
        }
        if self.turns > now {
            return;
        }
        let [high, low] = self.long();
        match self.at {
            At::Rest | At::Holds => self.turns = u64::MAX,
            At::Start => {
                self.clock = false;
                self.put_bit(now);
                self.at = At::Low;
                self.turns = now + low;
            }
            At::Low => self.lift(At::High, now),
            At::High => {
                let level = self.data_in;
                self.clock = false;
                if self.bit < 8 {
                    if self.listens_now() {
                        self.shifts = self.shifts << 1 | u32::from(level);
                    }
                    self.bit += 1;
                    self.put_bit(now);
                    (self.at, self.turns) = (At::Low, now + low);
                    return;
                }
                self.end_of_byte(level, now);
            }
            At::Again(0) => self.lift(At::Again(1), now),
            At::Again(_) => {
                self.data = false;
                self.raised |= sign::START;
                self.address();
                (self.at, self.turns) = (At::Start, now + high);
            }
            At::Stop(0) => self.lift(At::Stop(1), now),
            At::Stop(_) => {
                self.data = true;
                self.raised |= sign::STOP;
                (self.at, self.turns) = (At::Pause, now + low);
            }
            At::Pause => {
                (self.at, self.turns) = (At::Rest, u64::MAX);
                self.begin(now);
            }
        }
    }

    fn end_of_byte(&mut self, level: bool, now: u64) {
        if self.is_address {
            if level {
                self.fail(0);
                return self.stop(now);
            }
            let order = self.order.unwrap_or(0);
            self.is_address = false;
            (self.shifts, self.bit) = (order & 0xFF, 0);
            self.put_bit(now);
            (self.at, self.turns) = (At::Low, now + self.long()[1]);
            return;
        }
        if self.reads {
            if self.into.len() < DEEP {
                self.into.push_back(self.shifts as u8);
            } else {
                self.raised |= sign::TOO_MANY;
            }
        } else if level {
            self.fail(3);
            return self.stop(now);
        }
        if self.order.take().is_some_and(|o| o & 1 << 9 != 0) {
            self.stop(now);
        } else {
            self.go_on(now);
        }
    }

    fn all(&self) -> u32 {
        let empty = self.out.len() <= self.levels[1] as usize
            && (self.control >> 8 & 1 == 0 || self.order.is_none());
        let full = self.into.len() > self.levels[0] as usize;
        self.raised | if empty { sign::EMPTY } else { 0 } | if full { sign::FULL } else { 0 }
    }

    pub fn line(&self) -> bool {
        self.enable & 1 != 0 && self.all() & self.listens != 0
    }

    pub fn wants(&self) -> [bool; 2] {
        let on = self.enable & 1 != 0;
        [
            on && self.dma[0] & 2 != 0 && self.out.len() <= self.dma[1] as usize && self.source == 0,
            on && self.dma[0] & 1 != 0 && self.into.len() > self.dma[2] as usize,
        ]
    }

    pub fn read(&mut self, at: u32, quiet: &mut bool, now: u64) -> u32 {
        *quiet = !matches!(at, 0x10 | 0x40..=0x68 | 0xA8);
        match at {
            0x00 => self.control,
            0x04 => self.target,
            0x08 => self.own,
            0x10 => {
                if self.into.is_empty() {
                    self.raised |= sign::EMPTY_READ;
                }
                self.into.pop_front().unwrap_or(0).into()
            }
            0x14..=0x20 => self.counts[(at as usize - 0x14) / 4],
            0x2C => self.all() & self.listens,
            0x30 => self.listens,
            0x34 => self.all(),
            0x38 | 0x3C => self.levels[(at as usize - 0x38) / 4],
            0x40 => {
                self.raised = 0;
                self.source = 0;
                self.begin(now);
                0
            }
            0x44..=0x68 => {
                let which = [0, 1, 3, 5, 6, 7, 8, 9, 10, 11][(at as usize - 0x44) / 4];
                let was = self.raised >> which & 1;
                self.raised &= !(1 << which);
                if at == 0x54 {
                    self.source = 0;
                }
                was
            }
            0x6C => self.enable,
            0x70 => {
                let is_active = u32::from(self.at != At::Rest);
                is_active | is_active << 5
                    | u32::from(self.out.len() < DEEP) << 1
                    | u32::from(self.out.is_empty()) << 2
                    | u32::from(!self.into.is_empty()) << 3
                    | u32::from(self.into.len() >= DEEP) << 4
            }
            0x74 => self.out.len() as u32,
            0x78 => self.into.len() as u32,
            0x7C => self.hold,
            0x80 => self.source,
            0x88..=0x90 => self.dma[(at as usize - 0x88) / 4],
            0x94 => self.setup,
            0x9C => self.enable & 1,
            0xA0 => self.spikes,
            0xF8 => 0x3230_312A,
            0xFC => 0x4457_0140,
            _ => 0,
        }
    }

    pub fn write(&mut self, at: u32, value: u32, now: u64) {
        let is_off = self.enable & 1 == 0;
        match at {
            0x00 if is_off => self.control = value & 0x3FF,
            0x04 if is_off => self.target = value & 0xFFF,
            0x08 if is_off => self.own = value & 0x3FF,
            0x10 if self.source == 0 && !is_off => {
                if self.out.len() < DEEP {
                    self.out.push_back(value & 0x7FF);
                } else {
                    self.raised |= sign::OVER;
                }
            }
            0x14..=0x20 if is_off => self.counts[(at as usize - 0x14) / 4] = value & 0xFFFF,
            0x30 => self.listens = value & 0x1FFF,
            0x38 | 0x3C => self.levels[(at as usize - 0x38) / 4] = value & 15,
            0x6C => {
                self.enable = value & 7;
                if value & 1 == 0 {
                    self.out.clear();
                    self.into.clear();
                    (self.raised, self.source, self.order) = (0, 0, None);
                    // It ends what it began.
                    if self.at == At::Holds {
                        self.stop(now);
                    }
                } else if value & 2 != 0 {
                    self.enable &= !2;
                    if self.at != At::Rest {
                        self.fail(16);
                        if self.at == At::Holds {
                            self.stop(now);
                        }
                    }
                }
            }
            0x7C => self.hold = value & 0xFF_FFFF,
            0x88..=0x90 => self.dma[(at as usize - 0x88) / 4] = value & 15,
            0x94 => self.setup = value & 0xFF,
            0xA0 if is_off => self.spikes = value & 0xFF,
            _ => {}
        }
        self.begin(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Someone at address 0x48 who takes bytes and gives 0x90 and on.
    #[derive(Default)]
    struct Other {
        old: (bool, bool),
        bits: u32,
        count: u32,
        is_on: bool,
        is_mine: bool,
        reads: bool,
        next: u8,
        holds: bool,
        got: Vec<u8>,
        ends: usize,
    }

    impl Other {
        fn see(&mut self, data: bool, clock: bool) {
            let (old_data, old_clock) = std::mem::replace(&mut self.old, (data, clock));
            if clock && old_clock && old_data != data {
                (self.is_on, self.count, self.bits, self.holds) = (!data, 0, 0, false);
                self.is_mine = false;
                if data {
                    self.ends += 1;
                }
            } else if clock && !old_clock && self.is_on {
                self.bits = self.bits << 1 | u32::from(data);
                self.count += 1;
            } else if !clock && old_clock && self.is_on {
                self.holds = false;
                let gives = self.is_mine && self.reads;
                if self.count == 8 && !gives {
                    let byte = self.bits as u8;
                    if self.is_mine {
                        self.got.push(byte);
                    } else {
                        (self.is_mine, self.reads) = (byte >> 1 == 0x48, byte & 1 != 0);
                        self.next = 0x90;
                    }
                    self.holds = self.is_mine;
                } else if self.is_mine && self.reads {
                    if self.count == 9 {
                        self.next += u8::from(self.bits & 1 == 0) * u8::from(self.bits >> 1 & 0xFF != 0x91);
                    }
                    let k = if self.count == 9 { 0 } else { self.count };
                    self.holds = k < 8 && self.next >> (7 - k) & 1 == 0;
                }
                if self.count == 9 {
                    (self.count, self.bits) = (0, 0);
                }
            }
        }
    }

    fn talk(address: u32, orders: &[u32]) -> (I2c, Other) {
        let mut i = I2c::new(1);
        i.write(4, address, 0);
        i.write(0x6C, 1, 0);
        for o in orders {
            i.write(0x10, *o, 0);
        }
        let mut other = Other { old: (true, true), ..Other::default() };
        let mut now = 0;
        for _ in 0..5000 {
            let (data, clock) = (i.data && !other.holds, i.clock);
            other.see(data, clock);
            let data = i.data && !other.holds;
            i.hear(data, clock, now);
            if i.next() == u64::MAX {
                break;
            }
            now = i.next();
            i.look(now);
        }
        (i, other)
    }

    #[test]
    fn it_writes_and_reads() {
        let (mut i, other) = talk(0x48, &[0x05, 0x12, 1 << 10 | 1 << 8, 1 << 9 | 1 << 8]);
        assert_eq!(other.got, [5, 0x12]);
        assert_eq!(other.ends, 1);
        let q = &mut false;
        assert_eq!((i.read(0x78, q, 0), i.read(0x10, q, 0)), (2, 0x90));
        assert_eq!(i.read(0x34, q, 0) & (sign::ABORT | sign::STOP), sign::STOP);
    }

    #[test]
    fn nobody_answers() {
        let (mut i, other) = talk(0x20, &[0x05, 1 << 9 | 1]);
        assert_eq!((other.got.len(), other.ends), (0, 1));
        assert_eq!(i.read(0x80, &mut false, 0) & 0xFFFF, 1);
        assert_ne!(i.read(0x34, &mut false, 0) & sign::ABORT, 0);
    }
}
