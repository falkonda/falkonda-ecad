//! What a net itself has in the maps, so that ways for many nets can be searched at the same time
//! while all are counted.

use crate::grid::{BLOCKED, FREE, Maps, NO_SHEET, Rough, SQUARE, Span, USE_BITS};

const NONE: usize = usize::MAX;

/// The cells where the copper of a net is counted, of the maps that matter to it.
#[derive(Default)]
pub struct Own {
    /// For each sheet of tracks, where its bits start.
    tracks: Vec<usize>,
    /// The same for each kind of via of its class.
    vias: Vec<usize>,
    bits: Vec<u64>,
    /// Bits that are set, as the first and the one after the last.
    marked: Vec<(usize, usize)>,
    /// For squares of the wide and the thin map and those of each kind of via, how many other nets are in the
    /// way.
    rough: Vec<Vec<Rough>>,
    /// One bit for each square, of tracks and of vias, that is not the same as for all nets.
    special: [Vec<u64>; 2],
    changed: Vec<(usize, u32)>,
}

impl Own {
    /// Notes the cells of a net that were counted with `spans`. `planes` are the maps of its planes.
    pub fn mark(&mut self, maps: &Maps, net: u32, class: usize, planes: impl Iterator<Item = usize>, spans: &[Span]) {
        self.clear();
        let grid = &maps.grid;
        let (wide, neck) = maps.of_net[net as usize];
        let (wide, neck) = (wide as usize, neck as usize);
        let vias: Vec<usize> = maps.via_of[class].iter().map(|&v| v as usize).collect();
        self.tracks.clear();
        self.tracks.resize(maps.sheets.len(), NONE);
        let mut end = 0;
        for &k in [wide, neck].into_iter().chain(planes).flat_map(|k| &maps.tracks[k].on).filter(|&&k| k != NO_SHEET) {
            if self.tracks[k as usize] == NONE {
                self.tracks[k as usize] = end;
                end += grid.sheet;
            }
        }
        self.vias.clear();
        for (k, v) in vias.iter().enumerate() {
            // Kinds with the same map share its bits.
            let start = vias[..k].iter().position(|o| o == v).map_or(end, |o| self.vias[o]);
            end = end.max(start + grid.sheet);
            self.vias.push(start);
        }
        if self.bits.len() < end.div_ceil(64) {
            self.bits.resize(end.div_ceil(64), 0);
        }
        let all = maps.sheets.len();
        let mut squares: Vec<(usize, u32)> = Vec::new();
        for s in spans {
            let (map, row) = (s.map as usize, s.row as usize);
            let (start, layer) = match () {
                _ if map >= all && vias.contains(&(map - all)) => (self.vias[vias.iter().position(|&v| v == map - all).unwrap_or(0)], 0),
                _ if map < all && self.tracks[map] != NONE => (self.tracks[map], maps.sheets[map].layer),
                _ => continue,
            };
            let start = start + row * grid.columns;
            let (from, to) = (start + s.from as usize, start + s.to as usize);
            fill(&mut self.bits, from, to, true);
            self.marked.push((from, to));
            let line = ((layer * grid.square_rows + row / SQUARE) * grid.square_columns) as u32;
            let across = line + (s.from as usize / SQUARE) as u32..=line + ((s.to as usize - 1) / SQUARE) as u32;
            if map >= all {
                for k in (0..vias.len()).filter(|&k| vias[k] == map - all) {
                    squares.extend(across.clone().map(|i| (2 + k, i)));
                }
            } else {
                squares.extend(across.clone().filter(|_| map == maps.number_of(wide, layer)).map(|i| (0, i)));
                squares.extend(across.filter(|_| map == maps.number_of(neck, layer)).map(|i| (1, i)));
            }
        }
        for &(map, i) in &maps.squares_of[net as usize] {
            let map = map as usize;
            squares.extend((0..vias.len()).filter(|&k| map == all + vias[k]).map(|k| (2 + k, i)));
            if let Some(sheet) = maps.sheets.get(map) {
                squares.extend([(0, wide), (1, neck)].iter().filter(|s| maps.number_of(s.1, sheet.layer) == map).map(|s| (s.0, i)));
            }
        }
        squares.sort_unstable();
        squares.dedup();
        if self.rough.len() < 2 + vias.len() {
            self.rough.resize(2 + vias.len(), Vec::new());
        }
        for (k, list) in self.rough.iter_mut().enumerate() {
            let size = if k < 2 { grid.layers } else { 1 } * grid.squares();
            if list.len() != size {
                list.clear();
                list.resize(size, Rough::SAME);
            }
        }
        for (bits, size) in self.special.iter_mut().zip([grid.layers, 1]) {
            let size = (size * grid.squares()).div_ceil(64);
            if bits.len() != size {
                bits.clear();
                bits.resize(size, 0);
            }
        }
        for &(slot, i) in &squares {
            let (layer, at) = (i as usize / grid.squares(), i as usize % grid.squares());
            let (cells, start) = match slot {
                0 | 1 => {
                    let sheet = maps.number_of([wide, neck][slot], layer);
                    (&maps.sheets[sheet].cells, self.tracks[sheet])
                }
                k => (&maps.vias[vias[k - 2]].cells, self.vias[k - 2]),
            };
            let others = |cell: usize| {
                let owner = cells[cell] & BLOCKED;
                (owner == FREE || owner == net).then(|| self.others(cells[cell], start + cell))
            };
            self.rough[slot][i as usize] = grid.rough(at, others);
            self.special[(slot > 1) as usize][i as usize / 64] |= 1 << (i % 64);
        }
        self.changed = squares;
    }

    pub fn clear(&mut self) {
        for (from, to) in self.marked.drain(..) {
            fill(&mut self.bits, from, to, false);
        }
        for (slot, i) in self.changed.drain(..) {
            self.rough[slot][i as usize] = Rough::SAME;
            self.special[(slot > 1) as usize][i as usize / 64] = 0;
        }
    }

    /// Where the bits of a sheet of tracks start.
    pub fn of_tracks(&self, sheet: usize) -> usize {
        self.tracks[sheet]
    }

    /// The same of a kind of via.
    pub fn of_vias(&self, kind: usize) -> usize {
        self.vias[kind]
    }

    /// How many other nets are in the way in a cell, given its bit.
    #[inline]
    pub fn others(&self, cell: u32, bit: usize) -> u32 {
        let all = cell >> USE_BITS;
        if all == 0 { 0 } else { all - (self.bits[bit / 64] >> (bit % 64) & 1) as u32 }
    }

    /// Whether a square of tracks or of vias is not the same as for all nets.
    #[inline]
    pub fn is_special(&self, of_vias: bool, i: usize) -> bool {
        self.special[of_vias as usize][i / 64] >> (i % 64) & 1 == 1
    }

    /// What others have in a square: of the wide tracks, the thin ones, or a kind of via.
    #[inline]
    pub fn in_square(&self, slot: usize, i: usize, of_all: impl FnOnce() -> Rough) -> Rough {
        let own = self.rough[slot][i];
        if own == Rough::SAME { of_all() } else { own }
    }
}

fn fill(bits: &mut [u64], from: usize, to: usize, on: bool) {
    let mut set = |word: usize, mask: u64| if on { bits[word] |= mask } else { bits[word] &= !mask };
    let (first, last) = (from / 64, to / 64);
    let (low, high) = (u64::MAX << (from % 64), !(u64::MAX << (to % 64)));
    if first == last {
        set(first, low & high);
        return;
    }
    set(first, low);
    (first + 1..last).for_each(|w| set(w, u64::MAX));
    if high != 0 {
        set(last, high);
    }
}
