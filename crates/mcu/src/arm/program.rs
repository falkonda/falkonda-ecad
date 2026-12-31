//! The flash with the program: its bytes, and its instructions taken apart. A program may write to it, so it is
//! cut in pages, and only those that change are copied.

use super::ops::{Op, decode, is_long};
use std::sync::Arc;

/// Bytes of a page, as a power of two.
const PAGE: usize = 12;
const SIZE: usize = 1 << PAGE;

/// One instruction, taken apart, and its length in bytes.
#[derive(Clone, Copy, Debug)]
pub(super) struct Line {
    pub op: Op,
    pub size: u8,
}

impl Line {
    pub fn new(first: u16, second: u16, at: u32, is_big: bool) -> Line {
        Line { op: decode(first, second, at, is_big), size: if is_long(first) { 4 } else { 2 } }
    }
}

#[derive(Clone, Debug)]
struct Page {
    bytes: Box<[u8; SIZE]>,
    lines: Box<[Line]>,
}

#[derive(Clone, Debug)]
pub(super) struct Program {
    pages: Arc<Vec<Arc<Page>>>,
    size: usize,
    base: u32,
    is_big: bool,
}

impl Program {
    /// `size` is how much fits, if that is more than there is.
    pub fn new(bytes: &[u8], size: usize, base: u32, is_big: bool) -> Program {
        let size = size.max(bytes.len());
        let count = size.div_ceil(SIZE);
        let empty = Page { bytes: Box::new([0xFF; SIZE]), lines: vec![Line::new(!0, !0, 0, is_big); SIZE / 2].into() };
        let empty = Arc::new(empty);
        let pages = (0..count).map(|k| {
            let own = bytes.get(k * SIZE..).filter(|b| !b.is_empty());
            let Some(own) = own else { return empty.clone() };
            let mut page = [0xFF; SIZE];
            let own = &own[..own.len().min(SIZE)];
            page[..own.len()].copy_from_slice(own);
            Arc::new(Page { bytes: Box::new(page), lines: Box::new([]) })
        });
        let mut program = Program { pages: Arc::new(pages.collect()), size, base, is_big };
        for k in 0..count {
            if program.pages[k].lines.is_empty() {
                program.read_page(k);
            }
        }
        program
    }

    fn half(&self, k: usize) -> u16 {
        self.pages.get(k >> (PAGE - 1)).map_or(!0, |p| {
            let at = k * 2 & (SIZE - 1);
            u16::from_le_bytes([p.bytes[at], p.bytes[at + 1]])
        })
    }

    fn line_at(&self, k: usize) -> Line {
        Line::new(self.half(k), self.half(k + 1), self.base + k as u32 * 2, self.is_big)
    }

    fn read_page(&mut self, page: usize) {
        let from = page * SIZE / 2;
        let lines = (from..from + SIZE / 2).map(|k| self.line_at(k)).collect();
        self.page(page).lines = lines;
    }

    fn page(&mut self, k: usize) -> &mut Page {
        Arc::make_mut(&mut Arc::make_mut(&mut self.pages)[k])
    }

    #[inline(always)]
    pub fn line(&self, at: usize) -> Option<Line> {
        self.pages.get(at >> PAGE)?.lines.get((at & (SIZE - 1)) >> 1).copied()
    }

    /// So many bytes from a place on, at most four, as a number. A place is a multiple of the count or not.
    #[inline]
    pub fn load(&self, at: usize, count: usize) -> Option<u32> {
        if at + count > self.size {
            return None;
        }
        let k = at & (SIZE - 1);
        let page = &self.pages[at >> PAGE].bytes;
        if let Some(b) = page.get(k..k + count) {
            return Some(match *b {
                [a, b, c, d] => u32::from_le_bytes([a, b, c, d]),
                [a, b] => u16::from_le_bytes([a, b]).into(),
                _ => b[0].into(),
            });
        }
        Some((0..count).fold(0, |all, k| {
            let at = at + k;
            all | u32::from(self.pages[at >> PAGE].bytes[at & (SIZE - 1)]) << (8 * k)
        }))
    }

    /// Flash can only turn ones into zeros.
    pub fn burn(&mut self, at: usize, bytes: &[u8]) {
        for (k, new) in bytes.iter().enumerate() {
            let at = at + k;
            if at < self.size {
                self.page(at >> PAGE).bytes[at & (SIZE - 1)] &= new;
            }
        }
        // The one before may reach into it.
        for k in (at / 2).saturating_sub(1)..(at + bytes.len()).div_ceil(2) {
            if k * 2 < self.size {
                let line = self.line_at(k);
                self.page(k >> (PAGE - 1)).lines[k & (SIZE / 2 - 1)] = line;
            }
        }
    }

    /// Whole pages are ones again.
    pub fn erase(&mut self, from: usize, size: usize) {
        for k in from >> PAGE..(from + size).min(self.size).div_ceil(SIZE) {
            let empty = Line::new(!0, !0, 0, self.is_big);
            let page = self.page(k);
            page.bytes.fill(0xFF);
            page.lines.fill(empty);
        }
        if let Some(before) = (from / 2).checked_sub(1) {
            self.burn(before * 2, &[0xFF; 2]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_written_and_read() {
        let mut p = Program::new(&[0x00, 0xBF, 0x70, 0x47], 0x3000, 0x0800_0000, true);
        assert_eq!((p.load(0, 4), p.load(3, 1), p.load(4, 2)), (Some(0x4770_BF00), Some(0x47), Some(0xFFFF)));
        assert_eq!((p.load(0x2FFE, 4), p.load(0x2FFC, 4)), (None, Some(!0)));
        let was = p.clone();
        p.burn(0xFFE, &[0x4F, 0xF0, 0x05, 0x00]);
        assert_eq!(p.load(0xFFE, 4), Some(0x0005_F04F));
        assert_eq!(p.line(0xFFE).map(|l| l.size), Some(4), "it reaches over the end of a page");
        assert_ne!(p.line(0xFFE).unwrap().op, was.line(0xFFE).unwrap().op);
        assert_eq!(was.load(0xFFE, 4), Some(!0), "the copy stays");
        p.erase(0x1000, 0x1000);
        assert_eq!(p.load(0xFFE, 4), Some(0xFFFF_F04F));
        assert_eq!(p.load(0, 4), Some(0x4770_BF00));
    }
}
