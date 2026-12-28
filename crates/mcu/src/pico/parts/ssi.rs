//! The way to the flash when a program talks to it by itself, and the few words that a flash knows.

use std::collections::VecDeque;

#[derive(Clone, Debug)]
pub(super) struct Ssi {
    words: [u32; 64],
    /// What the flash has heard since it was chosen, and what it gave.
    heard: Vec<u8>,
    into: VecDeque<u8>,
    /// Which chip it is, so that two on a board differ.
    pub number: u32,
    /// Its size, as a power of two.
    pub size: u32,
}

impl Ssi {
    pub fn new(size: u32, number: u32) -> Ssi {
        Ssi { words: [0; 64], heard: Vec::new(), into: VecDeque::new(), number, size }
    }

    /// The choice went up, so the next word is a new one.
    pub fn let_go(&mut self) {
        self.heard.clear();
    }

    /// What it says while it hears another byte.
    fn answer(&self) -> u8 {
        let k = self.heard.len();
        match self.heard.first() {
            Some(0x9F) => [0, 0xEF, 0x40, self.size as u8].get(k).copied().unwrap_or(0),
            // Four bytes of nothing, then eight that no other one has.
            Some(0x4B) if k > 4 => {
                let n = 0xE660_5838_8300_0000u64 | u64::from(self.number);
                n.to_be_bytes().get(k - 5).copied().unwrap_or(0)
            }
            // Four wires are allowed, as they are when it leaves its maker.
            Some(0x35) => 2,
            Some(0x05) => 0,
            _ => 0xFF,
        }
    }

    pub fn read(&mut self, at: u32) -> u32 {
        match at {
            0x20 => 0,
            0x24 => self.into.len() as u32,
            0x28 => 2 | 1 << 2 | u32::from(!self.into.is_empty()) << 3 | u32::from(self.into.len() >= 16) << 4,
            0x58 => 0x5143_5049,
            0x5C => 0x3430_312A,
            0x60..0xF0 => self.into.pop_front().unwrap_or(0).into(),
            _ => self.words[at as usize / 4 % 64],
        }
    }

    /// `is_held` if the program holds the choice low by hand.
    pub fn write(&mut self, at: u32, value: u32, is_held: bool) {
        match at {
            0x08 => {
                self.words[2] = value & 1;
                if value & 1 == 0 {
                    self.into.clear();
                    if !is_held {
                        self.let_go();
                    }
                }
            }
            0x60..0xF0 => {
                if !is_held && self.into.is_empty() && self.heard.len() > 1 && self.heard[0] != 0x4B {
                    self.let_go();
                }
                let out = self.answer();
                self.heard.push(value as u8);
                self.into.push_back(out);
            }
            _ => self.words[at as usize / 4 % 64] = value,
        }
    }
}
