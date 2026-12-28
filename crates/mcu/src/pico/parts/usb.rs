//! The USB port as a device, and a computer at its other end that opens it as a serial port.

use crate::pico::TICKS;
use std::collections::VecDeque;

const MS: u64 = (TICKS / 1e3) as u64;
const US: u64 = (TICKS / 1e6) as u64;
/// A computer waits so long before it believes that something has been plugged in, and resets it so long.
const PLUGGED: u64 = 100 * MS;
const RESET: u64 = 10 * MS;
const ROOM: usize = 4096;

mod status {
    pub const VBUS: u32 = 1;
    pub const CONNECTED: u32 = 1 << 16;
    pub const SETUP: u32 = 1 << 17;
    pub const DONE: u32 = 1 << 18;
    pub const RESET: u32 = 1 << 19;
    pub const ACK: u32 = 1 << 30;
}

/// What the computer does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Host {
    Nobody,
    Plugged,
    Resets,
    /// The request with this number: it has asked, gets or gives data, or ends it.
    Asks(usize),
    Gets(usize),
    Gives(usize),
    Ends(usize),
    /// It has opened the port, or has found none.
    Open,
}

/// What came of one try.
enum Came {
    Bytes(Vec<u8>),
    /// Not now.
    Later,
    Refused,
}

#[derive(Clone, Debug)]
pub(super) struct Usb {
    memory: Box<[u8; ROOM]>,
    words: [u32; 40],
    status: u32,
    buffers: u32,
    stalls: u32,
    /// Which of its two buffers each way uses next.
    second: u32,
    host: Host,
    at: u64,
    answer: Vec<u8>,
    /// How long the description of all its ports is.
    long: [u8; 2],
    /// The port: the number of its interface, and the ways in and out.
    port: Option<[u8; 3]>,
    out: VecDeque<u8>,
    pub said: Vec<u8>,
    /// The beginning of the time since when frames are counted.
    begun: u64,
    frame: u64,
}

impl Usb {
    pub fn new() -> Usb {
        Usb {
            memory: Box::new([0; ROOM]),
            words: [0; 40],
            status: 0,
            buffers: 0,
            stalls: 0,
            second: 0,
            host: Host::Nobody,
            at: u64::MAX,
            answer: Vec::new(),
            long: [9, 0],
            port: None,
            out: VecDeque::new(),
            said: Vec::new(),
            begun: 0,
            frame: 0,
        }
    }

    /// Whether a program is at work with a serial port here.
    pub fn is_open(&self) -> bool {
        self.host == Host::Open && self.port.is_some()
    }

    pub fn is_host(&self) -> bool {
        self.words[16] & 2 != 0
    }

    pub fn hear(&mut self, bytes: &[u8], now: u64) {
        self.out.extend(bytes);
        self.stir(now);
    }

    fn word(&self, at: usize) -> u32 {
        u32::from_le_bytes([0, 1, 2, 3].map(|k| self.memory[(at + k) % ROOM]))
    }

    fn set_word(&mut self, at: usize, value: u32) {
        for (k, b) in value.to_le_bytes().into_iter().enumerate() {
            self.memory[(at + k) % ROOM] = b;
        }
    }

    /// Something is another way for it, so the computer finds it with its next question.
    fn stir(&mut self, now: u64) {
        if !matches!(self.host, Host::Nobody | Host::Plugged | Host::Resets) {
            self.at = self.at.min(now + 5 * US);
        }
    }

    pub fn next(&self) -> u64 {
        // The beat of its frames only if a program listens to it.
        let beats = self.words[36] >> 17 & 1 != 0 && self.has_frames();
        self.at.min(if beats { self.begun + (self.frame + 1) * MS } else { u64::MAX })
    }

    fn has_frames(&self) -> bool {
        !matches!(self.host, Host::Nobody | Host::Plugged | Host::Resets)
    }

    /// The buffer of one way that comes next: where its half of the control is, and where its bytes are.
    fn buffer(&mut self, way: usize) -> (usize, usize, u32) {
        let at = 0x80 + way * 4;
        let control = self.word(at);
        if control >> 12 & 1 != 0 {
            self.second &= !(1 << way);
            self.set_word(at, control & !(1 << 12));
        }
        let ways = if way < 2 { self.words[19] & 1 << 30 } else { self.word(way * 4) };
        let base = if way < 2 { 0x100 } else { (ways & 0xFFC0) as usize };
        let is_double = ways >> 30 & 1 != 0;
        let k = if is_double { (self.second >> way & 1) as usize } else { 0 };
        (at + 2 * k, base + 64 * k, ways)
    }

    fn used(&mut self, way: usize, at: usize, control: u32, ways: u32) {
        let [low, high] = (control as u16).to_le_bytes();
        (self.memory[at], self.memory[at + 1]) = (low, high);
        let second = self.second >> way & 1 != 0;
        self.second ^= u32::from(ways >> 30 & 1 != 0) << way;
        let tells = if way < 2 { self.words[19] } else { ways };
        if tells >> 29 & 1 != 0 || tells >> 28 & 1 != 0 && second {
            self.buffers |= 1 << way;
        }
        self.status |= if control >> 14 & 1 != 0 { status::DONE } else { 0 } | status::ACK;
    }

    fn half(&self, at: usize) -> u32 {
        u16::from_le_bytes([self.memory[at], self.memory[at + 1]]).into()
    }

    fn is_refused(&self, way: usize, control: u32) -> bool {
        control >> 11 & 1 != 0 && (way > 1 || self.words[26] >> way & 1 != 0)
    }

    /// The computer asks a way for its bytes.
    fn get(&mut self, end: u8) -> Came {
        let way = usize::from(end & 15) * 2;
        let (at, from, ways) = self.buffer(way);
        let control = self.half(at);
        if self.is_refused(way, control) {
            return Came::Refused;
        }
        if control >> 10 & 1 == 0 || control >> 15 & 1 == 0 {
            return Came::Later;
        }
        let bytes = (0..(control & 0x3FF) as usize).map(|k| self.memory[(from + k) % ROOM]).collect();
        self.used(way, at, control & !(1 << 15 | 1 << 10), ways);
        Came::Bytes(bytes)
    }

    fn give(&mut self, end: u8, bytes: &[u8]) -> Came {
        let way = usize::from(end & 15) * 2 + 1;
        let (at, to, ways) = self.buffer(way);
        let control = self.half(at);
        if self.is_refused(way, control) {
            return Came::Refused;
        }
        if control >> 10 & 1 == 0 {
            return Came::Later;
        }
        for (k, b) in bytes.iter().enumerate() {
            self.memory[(to + k) % ROOM] = *b;
        }
        self.used(way, at, control & !(1 << 10 | 0x3FF) | 1 << 15 | bytes.len() as u32, ways);
        Came::Bytes(Vec::new())
    }

    /// What the computer asks, one after the other, until the port is open.
    fn request(&self, k: usize) -> Option<([u8; 8], &'static [u8])> {
        /// 115200 baud, as it makes no difference here.
        const LINE: [u8; 7] = [0x00, 0xC2, 0x01, 0x00, 0x00, 0x00, 0x08];
        let port = self.port.map_or(0, |p| p[0]);
        let has_port = self.port.is_some();
        Some(match k {
            0 => ([0x80, 6, 0, 1, 0, 0, 64, 0], &[]),
            1 => ([0x00, 5, 7, 0, 0, 0, 0, 0], &[]),
            2 => ([0x80, 6, 0, 1, 0, 0, 18, 0], &[]),
            3 => ([0x80, 6, 0, 2, 0, 0, 9, 0], &[]),
            4 => {
                let long = self.long;
                ([0x80, 6, 0, 2, 0, 0, long[0], long[1]], &[])
            }
            5 => ([0x00, 9, 1, 0, 0, 0, 0, 0], &[]),
            6 if has_port => ([0x21, 0x20, 0, 0, port, 0, 7, 0], &LINE),
            7 if has_port => ([0x21, 0x22, 3, 0, port, 0, 0, 0], &[]),
            _ => return None,
        })
    }

    /// Looks for a serial port in what the device tells about itself.
    fn find_port(&mut self) {
        let all = std::mem::take(&mut self.answer);
        let (mut at, mut control, mut is_data) = (0, None, false);
        let (mut from, mut to) = (None, None);
        while let Some(&[size, kind]) = all.get(at..at + 2) {
            let piece = all.get(at..at + usize::from(size)).unwrap_or(&[]);
            match (kind, piece) {
                (4, [_, _, number, _, _, class, sub, ..]) => {
                    is_data = *class == 10 && control.is_some() && from.is_none();
                    if *class == 2 && *sub == 2 && control.is_none() {
                        control = Some(*number);
                    }
                }
                (5, [_, _, end, how, ..]) if is_data && how & 3 == 2 => {
                    if end & 0x80 != 0 { from = Some(end & 15) } else { to = Some(*end) }
                }
                _ => {}
            }
            if size < 2 {
                break;
            }
            at += usize::from(size);
        }
        self.port = control.zip(from).zip(to).map(|((c, f), t)| [c, f, t]);
    }

    /// Time on the wire, with what surrounds the bytes.
    fn long(bytes: usize) -> u64 {
        (bytes as u64 + 15) * 8 * US / 12
    }

    fn begin(&mut self, k: usize, now: u64) {
        let Some((ask, _)) = self.request(k) else {
            self.host = Host::Open;
            self.at = now;
            return;
        };
        self.memory[..8].copy_from_slice(&ask);
        self.status |= status::SETUP;
        self.words[26] &= !3;
        // A new request ends what was before.
        self.host = Host::Asks(k);
        self.at = now + Usb::long(8);
    }

    pub fn look(&mut self, now: u64) {
        if self.has_frames() {
            self.frame = now.saturating_sub(self.begun) / MS;
        }
        if self.at > now {
            return;
        }
        self.at = u64::MAX;
        let long = |k: usize| now + Usb::long(k);
        match self.host {
            Host::Nobody => {}
            Host::Plugged => {
                self.status |= status::RESET | status::CONNECTED;
                (self.host, self.at) = (Host::Resets, now + RESET);
            }
            Host::Resets => {
                (self.begun, self.frame) = (now, 0);
                self.port = None;
                self.begin(0, now);
            }
            Host::Asks(k) => {
                let Some((ask, _)) = self.request(k) else { return };
                let wants = u16::from_le_bytes([ask[6], ask[7]]);
                self.answer.clear();
                (self.host, self.at) = match (wants, ask[0] >> 7) {
                    (0, _) => (Host::Ends(k), now),
                    (_, 0) => (Host::Gives(k), now),
                    _ => (Host::Gets(k), now),
                };
            }
            Host::Gets(k) => match self.get(0) {
                Came::Later => {}
                Came::Refused => self.begin(k + 1, now + MS),
                Came::Bytes(bytes) => {
                    let wants = self.request(k).map_or(0, |r| usize::from(u16::from_le_bytes([r.0[6], r.0[7]])));
                    self.answer.extend(&bytes);
                    if bytes.len() < 64 || self.answer.len() >= wants {
                        self.host = Host::Ends(k);
                    }
                    self.at = long(bytes.len());
                }
            },
            Host::Gives(k) => {
                let bytes = self.request(k).map_or(&[][..], |r| r.1);
                match self.give(0, bytes) {
                    Came::Later => {}
                    _ => (self.host, self.at) = (Host::Ends(k), long(bytes.len())),
                }
            }
            Host::Ends(k) => {
                // The end goes the other way than the data.
                let gets = self.request(k).is_none_or(|r| r.0[0] >> 7 == 0);
                let came = if gets { self.get(0) } else { self.give(0, &[]) };
                if matches!(came, Came::Later) {
                    return;
                }
                if k == 3 {
                    self.long = self.answer.get(2..4).map_or([9, 0], |b| [b[0], b[1]]);
                }
                if k == 4 {
                    self.find_port();
                }
                // A device may take two milliseconds until it has its new address.
                self.begin(k + 1, now + if k == 1 { 2 * MS } else { 100 * US });
            }
            Host::Open => {
                let Some([_, from, to]) = self.port else { return };
                let mut used = 0;
                if let Came::Bytes(bytes) = self.get(from) {
                    used += bytes.len() + 1;
                    self.said.extend(bytes);
                }
                if !self.out.is_empty() {
                    let some: Vec<u8> = self.out.iter().take(64).copied().collect();
                    if let Came::Bytes(_) = self.give(to, &some) {
                        self.out.drain(..some.len());
                        used += some.len() + 1;
                    }
                }
                if used > 0 {
                    self.at = long(used);
                }
            }
        }
    }

    fn raw(&self) -> u32 {
        let s = self.status;
        let bit = |is: bool, k: u32| u32::from(is) << k;
        bit(s & status::DONE != 0, 3)
            | bit(self.buffers != 0, 4)
            | bit(self.status_now() & status::VBUS != 0, 11)
            | bit(s & status::RESET != 0, 12)
            | bit(s & status::CONNECTED != 0, 13)
            | bit(s & status::SETUP != 0, 16)
            | bit(self.has_frames() && self.frame != u64::from(self.words[18]), 17)
            | bit(self.stalls != 0, 19)
    }

    fn status_now(&self) -> u32 {
        // The program can say by itself that the plug is in, or a pin does.
        let power = self.words[30];
        let is_in = power >> 3 & 1 == 0 || power >> 2 & 1 != 0;
        self.status | if is_in { status::VBUS } else { 0 } | 1 << 2
    }

    pub fn line(&self) -> bool {
        self.raw() & self.words[36] | self.words[37] != 0
    }

    pub fn read_memory(&self, at: u32) -> u32 {
        self.word(at as usize & !3)
    }

    pub fn write_memory(&mut self, at: u32, bytes: &[u8], now: u64) {
        for (k, b) in bytes.iter().enumerate() {
            self.memory[(at as usize + k) % ROOM] = *b;
        }
        if at < 0x100 {
            self.stir(now);
        }
    }

    pub fn read(&mut self, at: u32) -> u32 {
        match at {
            0x48 => {
                self.words[18] = self.frame as u32;
                self.frame as u32 & 0x7FF
            }
            0x50 => self.status_now(),
            0x58 => self.buffers,
            0x5C => self.second,
            0x64 => self.words[24],
            0x70 => self.stalls,
            0x8C => self.raw(),
            0x98 => self.raw() & self.words[36] | self.words[37],
            _ => self.words[at as usize / 4 % 40],
        }
    }

    pub fn write(&mut self, at: u32, value: u32, now: u64) {
        match at {
            0x50 => self.status &= !value,
            0x58 => self.buffers &= !value,
            0x70 => self.stalls &= !value,
            0x64 | 0x8C | 0x98 | 0x48 => {}
            _ => self.words[at as usize / 4 % 40] = value,
        }
        let is_plugged = self.words[16] & 3 == 1 && self.words[19] >> 16 & 1 != 0;
        if is_plugged && self.host == Host::Nobody {
            (self.host, self.at) = (Host::Plugged, now + PLUGGED);
        } else if !is_plugged && self.host != Host::Nobody {
            (self.host, self.at, self.second) = (Host::Nobody, u64::MAX, 0);
        }
        self.stir(now);
    }
}
