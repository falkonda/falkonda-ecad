//! What usual board houses can make, from their own pages. Where each number is from stands in
//! `docs/notes/design-rules.md`. They change, so each page has the day on which it was read.

use crate::sizes::{Limit, Sizes};
use ecad_board::{Board, Layer};
use ecad_flex::Flex;

/// A board house.
#[derive(Clone, Copy, Debug)]
pub struct Factory {
    pub name: &'static str,
    /// Where its limits stand.
    pub page: &'static str,
    /// The day on which they were read there.
    pub read: &'static str,
    pub(crate) can: fn(Sort) -> Option<Can>,
    /// The largest board, the longer side first.
    pub(crate) largest: fn(Sort) -> Option<[f64; 2]>,
    /// What it says that it does not make at all.
    pub(crate) refuses: fn(Sort) -> Option<&'static str>,
    /// Whether it makes vias that end inside the board. Not said by all.
    pub(crate) short_vias: Option<bool>,
}

/// What of a board can be bent.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Film {
    None,
    Some,
    All,
}

/// What kind of board it is, as far as factories have other limits for it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Sort {
    pub layers: usize,
    pub film: Film,
    /// The thickest copper, in micrometres.
    pub copper: i32,
}

/// A rigid board with so many layers of usual copper.
impl From<usize> for Sort {
    fn from(layers: usize) -> Sort {
        Sort { layers, film: Film::None, copper: 35 }
    }
}

impl Sort {
    pub fn of(board: &Board) -> Sort {
        Sort::with(board, &Flex::of(board))
    }

    pub(crate) fn with(board: &Board, flex: &Flex) -> Sort {
        let layers = board.layers.iter().filter(|l| l.layer.is_copper()).count();
        let film = match () {
            () if flex.is_whole => Film::All,
            () if flex.areas.is_empty() => Film::None,
            () => Film::Some,
        };
        let copper = flex.sheets.iter().filter(|s| s.layer.is_some_and(Layer::is_copper)).map(|s| s.thickness / 1_000);
        Sort { layers, film, copper: copper.max().unwrap_or(35) }
    }
}

/// The least that a board house makes, in millimetres.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Can {
    pub(crate) track: f64,
    pub(crate) gap: f64,
    pub(crate) hole: f64,
    pub(crate) ring: f64,
    pub(crate) edge: f64,
    pub(crate) between_holes: f64,
    /// Not said by all.
    pub(crate) hole_to_copper: Option<f64>,
    /// Smaller than this costs more.
    pub(crate) cheap: Cheap,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Cheap {
    pub(crate) track: f64,
    pub(crate) gap: f64,
    pub(crate) hole: f64,
    pub(crate) ring: f64,
    /// A hole smaller than the first costs more in a via smaller than the second.
    pub(crate) small: Option<(f64, f64)>,
}

/// What a board house says to the sizes of a board.
#[derive(Clone, PartialEq, Debug)]
pub enum Verdict {
    Fine,
    /// It can, but wants more money for this.
    Dearer(String),
    /// It can make these sizes, but the check would let something pass that it can't. Its limits help.
    Limits(String),
    /// It can't make this.
    No(String),
    /// Its page says nothing about such boards.
    Unknown,
}

const READ: &str = "2026-12-27";

pub const FACTORIES: [Factory; 4] = [
    Factory {
        name: "JLCPCB",
        page: "jlcpcb.com/capabilities/Capabilities",
        read: READ,
        can: jlcpcb,
        largest: |s| Some(match s.layers {
            _ if s.film == Film::All => [490.0, 234.0],
            0..=2 => [670.0, 600.0],
            3..=5 => [663.0, 593.0],
            _ => [656.0, 586.0],
        }),
        refuses: |s| (s.film == Film::Some).then_some("It makes boards of film, but none that are flexible in some parts only"),
        short_vias: Some(true),
    },
    Factory {
        name: "PCBWay",
        page: "www.pcbway.com/capabilities.html",
        read: READ,
        can: pcbway,
        largest: |s| Some(match s.film {
            Film::All => [698.0, 220.0],
            Film::Some => [620.0, 500.0],
            Film::None if s.layers > 2 => [1150.0, 560.0],
            Film::None => [1200.0, 600.0],
        }),
        refuses: |_| None,
        short_vias: Some(true),
    },
    Factory {
        name: "OSH Park",
        page: "docs.oshpark.com/services",
        read: READ,
        can: osh_park,
        largest: |s| (s.film == Film::All).then_some([406.0, 254.0]),
        refuses: |_| None,
        short_vias: Some(false),
    },
    Factory {
        name: "AISLER",
        page: "community.aisler.net/t/pcb-design-rules/41",
        read: READ,
        can: aisler,
        largest: |_| None,
        refuses: |_| None,
        short_vias: None,
    },
];

/// Of film, as jlcpcb.com/capabilities/flex-pcb-capabilities had it on 2026-12-30. It says nothing about how near
/// two holes may be.
fn jlcpcb_film(s: Sort) -> Option<Can> {
    let hole = match s.layers {
        0..=2 => 0.1,
        4 => 0.15,
        _ => return None,
    };
    let least = match s.copper {
        ..=12 => 0.0762,
        13..=18 => 0.0889,
        _ => 0.1016,
    };
    let cheap = Cheap { track: least, gap: least, hole: 0.3, ring: 0.125, small: None };
    Some(Can { track: least, gap: least, hole, ring: 0.1, edge: 0.3, between_holes: 0.0, hole_to_copper: None, cheap })
}

fn jlcpcb(s: Sort) -> Option<Can> {
    if s.film != Film::None {
        return jlcpcb_film(s);
    }
    let layers = s.layers;
    let least = if layers > 2 { 0.09 } else { 0.1 };
    let cheap = Cheap { track: least, gap: least, hole: 0.2, ring: 0.05, small: Some((0.3, 0.45)) };
    Some(Can {
        track: least,
        gap: least,
        hole: 0.15,
        ring: 0.05,
        edge: 0.2,
        between_holes: 0.2,
        hole_to_copper: Some(0.2),
        cheap,
    })
}

/// Of film or partly of film, as www.pcbway.com/fpc-rigid-flex-pcb.html had it on 2026-12-30. It says nothing about
/// how near copper may be to the edge, or two holes to each other.
fn pcbway_film(s: Sort) -> Option<Can> {
    let (most, least) = if s.film == Film::All { (12, 0.0508) } else { (26, 0.065) };
    let cheap = Cheap { track: 0.0762, gap: 0.0762, hole: 0.15, ring: 0.1524, small: None };
    let can = Can { track: least, gap: least, hole: 0.1, ring: 0.125, edge: 0.0, between_holes: 0.0, hole_to_copper: None, cheap };
    (s.layers <= most).then_some(can)
}

fn pcbway(s: Sort) -> Option<Can> {
    if s.film != Film::None {
        return pcbway_film(s);
    }
    let layers = s.layers;
    let hole_to_copper = match layers {
        0..=2 => None,
        3..=4 => Some(0.178),
        5..=6 => Some(0.203),
        7..=8 => Some(0.229),
        _ => Some(0.254),
    };
    let cheap = Cheap { track: 0.1, gap: 0.1, hole: 0.2, ring: 0.15, small: None };
    Some(Can {
        track: 0.1,
        gap: 0.1,
        hole: 0.15,
        ring: 0.15,
        edge: 0.25,
        between_holes: 0.28,
        hole_to_copper,
        cheap,
    })
}

/// Its limits for film are from docs.oshpark.com/services/flex, on 2026-12-30: like its two layers, but copper may be
/// nearer to the edge.
fn osh_park(s: Sort) -> Option<Can> {
    let (track, hole, ring) = match s.layers {
        _ if s.film == Film::Some || (s.film == Film::All && s.layers > 2) => return None,
        0..=2 => (0.1524, 0.254, 0.127),
        3..=4 => (0.127, 0.254, 0.1016),
        5..=6 => (0.127, 0.2032, 0.1016),
        _ => return None,
    };
    let cheap = Cheap { track, gap: track, hole, ring, small: None };
    Some(Can {
        track,
        gap: track,
        hole,
        ring,
        edge: if s.film == Film::All { 0.1524 } else { 0.381 },
        between_holes: 0.127,
        hole_to_copper: None,
        cheap,
    })
}

fn aisler(s: Sort) -> Option<Can> {
    // Nothing on its pages is about film.
    let layers = if s.film == Film::None { s.layers } else { return None };
    let fine = Cheap { track: 0.125, gap: 0.125, hole: 0.25, ring: 0.1, small: None };
    // Its simple service for two layers has limits of its own.
    let cheap = match layers {
        0..=2 => Cheap { track: 0.2, gap: 0.15, hole: 0.3, ring: 0.175, small: None },
        3..=4 => fine,
        _ => return None,
    };
    let Cheap { track, gap, hole, ring, .. } = fine;
    Some(Can { track, gap, hole, ring, edge: 0.3, between_holes: 0.3, hole_to_copper: None, cheap })
}

/// Rounding in files must not make a size too small.
const NEARLY: f64 = 1e-4;

pub(crate) fn is_less(a: f64, b: f64) -> bool {
    a < b - NEARLY
}

/// The smallest sizes that a board uses.
pub(crate) struct Used {
    pub track: f64,
    pub gap: f64,
    pub hole: f64,
    pub ring: f64,
    pub edge: f64,
    pub between_holes: f64,
    pub hole_to_copper: f64,
    /// Each via with its hole.
    pub vias: Vec<(f64, f64)>,
}

impl Factory {
    /// Whether it can make a board with these sizes, and whether that costs more.
    pub fn judge(&self, sizes: &Sizes, sort: impl Into<Sort>) -> Verdict {
        let sort = sort.into();
        if let Some(why) = (self.refuses)(sort) {
            return Verdict::No(why.to_owned());
        }
        let Some(can) = (self.can)(sort) else { return Verdict::Unknown };
        let used = sizes.used();
        let too_small = |list: &[(&str, f64, f64)]| {
            let small = list.iter().filter(|(_, is, least)| is_less(*is, *least));
            let words = small.map(|(what, is, least)| {
                format!("{what} {} mm, not {}", short(*least), short(*is))
            });
            words.collect::<Vec<_>>().join(", ")
        };
        let to_copper = can.hole_to_copper.unwrap_or(0.0);
        let no = too_small(&[
            ("tracks", used.track, can.track),
            ("gaps", used.gap, can.gap),
            ("holes", used.hole, can.hole),
            ("rings around holes", used.ring, can.ring),
        ]);
        if !no.is_empty() {
            return Verdict::No(format!("Needs at least: {no}"));
        }
        // Nothing says yet that something is so close, only that it may be.
        let limits = too_small(&[
            ("copper to the edge", used.edge, can.edge),
            ("hole to hole", used.between_holes, can.between_holes),
            ("hole to copper", used.hole_to_copper, to_copper),
        ]);
        let cheap = can.cheap;
        let mut more = too_small(&[
            ("tracks", used.track, cheap.track),
            ("gaps", used.gap, cheap.gap),
            ("holes", used.hole, cheap.hole),
            ("rings around holes", used.ring, cheap.ring),
        ]);
        if more.is_empty()
            && let Some((hole, via)) = cheap.small
            && let Some(v) = used.vias.iter().find(|v| is_less(v.1, hole) && is_less(v.0, via))
        {
            more = format!("vias {via} mm, not {}, with holes under {hole} mm", short(v.0));
        }
        match (limits.is_empty(), more.is_empty()) {
            (_, false) => Verdict::Dearer(format!("Without extra cost: {more}")),
            (false, _) => Verdict::Limits(format!("Its limits are wider: {limits}")),
            _ => Verdict::Fine,
        }
    }

    /// Makes its limits those of the board. Sizes that it can't make grow to what it can, all others stay.
    /// `None` if it says nothing about such boards.
    pub fn apply(&self, sizes: &mut Sizes, sort: impl Into<Sort>) -> Option<()> {
        let sort = sort.into();
        let can = (self.can)(sort).filter(|_| (self.refuses)(sort).is_none())?;
        sizes.grow(can.track, can.gap, can.hole, can.ring);
        let used = sizes.used();
        // What costs more is a limit only if the board does without it already.
        let limit = |now: f64, cheap: f64, least: f64| now.min(cheap).max(least);
        let hole = limit(used.hole, can.cheap.hole, can.hole);
        let ring = limit(used.ring, can.cheap.ring, can.ring);
        let vias = used.vias.iter().map(|v| v.0).fold(f64::INFINITY, f64::min);
        for (of, value) in [
            (Limit::Track, limit(used.track, can.cheap.track, can.track)),
            (Limit::Gap, limit(used.gap, can.cheap.gap, can.gap)),
            (Limit::Hole, hole),
            (Limit::Ring, ring),
            (Limit::Via, vias.min(hole + 2.0 * ring)),
            (Limit::Edge, can.edge),
            (Limit::BetweenHoles, can.between_holes),
            (Limit::HoleToCopper, can.hole_to_copper.unwrap_or(0.2)),
        ] {
            sizes.set_limit(of, value).ok();
        }
        Some(())
    }

    /// Whether the limits of the board are those of this one.
    pub fn is_chosen(&self, sizes: &Sizes, sort: impl Into<Sort>) -> bool {
        let mut same = sizes.clone();
        self.apply(&mut same, sort).is_some() && same == *sizes
    }
}

/// A length without zeros at its end.
pub(crate) fn short(mm: f64) -> f64 {
    (mm * 1e4).round() / 1e4
}
