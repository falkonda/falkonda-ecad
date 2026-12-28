//! What usual board houses can make, from their own pages. Where each number is from stands in
//! `docs/notes/design-rules.md`. They change, so each page has the day on which it was read.

use crate::sizes::{Limit, Sizes};

/// A board house.
#[derive(Clone, Copy, Debug)]
pub struct Factory {
    pub name: &'static str,
    /// Where its limits stand.
    pub page: &'static str,
    /// The day on which they were read there.
    pub read: &'static str,
    /// By the number of copper layers.
    pub(crate) can: fn(usize) -> Option<Can>,
    /// The largest board, the longer side first, by the number of copper layers.
    pub(crate) largest: fn(usize) -> Option<[f64; 2]>,
    /// Whether it makes vias that end inside the board. Not said by all.
    pub(crate) short_vias: Option<bool>,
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
    /// Its page says nothing about boards with so many layers.
    Unknown,
}

const READ: &str = "2026-12-27";

pub const FACTORIES: [Factory; 4] = [
    Factory {
        name: "JLCPCB",
        page: "jlcpcb.com/capabilities/Capabilities",
        read: READ,
        can: jlcpcb,
        largest: |layers| Some(match layers {
            0..=2 => [670.0, 600.0],
            3..=5 => [663.0, 593.0],
            _ => [656.0, 586.0],
        }),
        short_vias: Some(true),
    },
    Factory {
        name: "PCBWay",
        page: "www.pcbway.com/capabilities.html",
        read: READ,
        can: pcbway,
        largest: |layers| Some(if layers > 2 { [1150.0, 560.0] } else { [1200.0, 600.0] }),
        short_vias: Some(true),
    },
    Factory {
        name: "OSH Park",
        page: "docs.oshpark.com/services",
        read: READ,
        can: osh_park,
        largest: |_| None,
        short_vias: Some(false),
    },
    Factory {
        name: "AISLER",
        page: "community.aisler.net/t/pcb-design-rules/41",
        read: READ,
        can: aisler,
        largest: |_| None,
        short_vias: None,
    },
];

fn jlcpcb(layers: usize) -> Option<Can> {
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

fn pcbway(layers: usize) -> Option<Can> {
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

fn osh_park(layers: usize) -> Option<Can> {
    let (track, hole, ring) = match layers {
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
        edge: 0.381,
        between_holes: 0.127,
        hole_to_copper: None,
        cheap,
    })
}

fn aisler(layers: usize) -> Option<Can> {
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
    pub fn judge(&self, sizes: &Sizes, layers: usize) -> Verdict {
        let Some(can) = (self.can)(layers) else { return Verdict::Unknown };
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
    /// `None` if it says nothing about so many layers.
    pub fn apply(&self, sizes: &mut Sizes, layers: usize) -> Option<()> {
        let can = (self.can)(layers)?;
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
    pub fn is_chosen(&self, sizes: &Sizes, layers: usize) -> bool {
        let mut same = sizes.clone();
        self.apply(&mut same, layers).is_some() && same == *sizes
    }
}

/// A length without zeros at its end.
pub(crate) fn short(mm: f64) -> f64 {
    (mm * 1e4).round() / 1e4
}
