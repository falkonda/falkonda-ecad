//! Chips with many balls below, where each ball goes down by itself.
//!
//! Saving vias is wrong there: a track that goes between the balls to a via further away shuts the way of all
//! balls that it passes, so in the end most of them fight for the top layer. And what goes down below the chip
//! has to come up again elsewhere, so vias are cheap for the whole net, not only below the chip.

use crate::solid::Solid;
use crate::task::{Gap, LEAST_GAP, Task, Thing};
use ecad_board::{Board, PadKind};
use ecad_geom::{Nm, Rect, Vec2};
use std::sync::Arc;

/// What a via costs such nets, in millimetres of track.
pub(crate) const PRICE: f64 = 0.4;

/// Which nets start below a chip with so many balls that each should have a via of its own.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Down {
    #[default]
    Never,
    /// Only if vias may end inside the board, then from the start, though such vias come later. Others have no room between its
    /// balls, but only in the few places without some, so each via that is not needed is in the way.
    Short,
    Always,
}

impl Down {
    /// Whether vias are cheap for it on a board that may have some that end inside.
    pub(crate) fn is_on(self, has_short_vias: bool) -> bool {
        self == Down::Always || self == Down::Short && has_short_vias
    }
}

/// Marks the nets of chips with so many balls so close together that not all of them get out on one layer.
pub(crate) fn mark(board: &Board, task: &mut Task) {
    /// All balls of smaller ones are close to the rim. Memory chips have 78 or 96.
    const LEAST: usize = 64;
    /// Balls that are further apart let several tracks through.
    const PITCH: f64 = 1.3e6;
    /// How many places of the grid have balls, at least. Chips with pins along their rim have far fewer.
    const FULL: f64 = 0.5;
    if task.layers.len() < 4 {
        return;
    }
    for f in &board.footprints {
        let pads: Vec<_> = f.pads.iter().filter(|p| p.kind == PadKind::Smd && task.layers.iter().any(|&l| p.layers.contains(l))).collect();
        if pads.len() < LEAST {
            continue;
        }
        let at: Vec<_> = pads.iter().map(|p| p.position.vec()).collect();
        let nearest = |i: usize| (0..at.len()).filter(|&k| k != i).map(|k| (at[k] - at[i]).length()).fold(f64::INFINITY, f64::min);
        let mut pitches: Vec<f64> = (0..at.len()).map(nearest).collect();
        pitches.sort_by(f64::total_cmp);
        let pitch = pitches[pitches.len() / 2];
        let (width, height) = Rect::of(at.iter().map(|b| b.round())).size();
        let places = (width as f64 / pitch + 1.0) * (height as f64 / pitch + 1.0);
        if pitch < PITCH && pads.len() as f64 > FULL * places {
            let ball = pads.iter().map(|p| p.stack.on(task.layers[0]).size).map(|s| s.x.min(s.y) as f64 / 2.0).fold(f64::INFINITY, f64::min);
            for p in pads.iter().filter(|p| p.net.0 != 0) {
                let class = task.nets[p.net.0 as usize].class;
                let via = task.classes[class].small_via.unwrap_or(task.classes[class].via);
                let gap = task.gap_at([class; 2], 1, p.position.vec()).via.max(LEAST_GAP);
                let has_room = pitch * std::f64::consts::FRAC_1_SQRT_2 >= via.width / 2.0 + gap + ball;
                let net = &mut task.nets[p.net.0 as usize];
                net.goes_down = net.goes_down.max(if has_room { Down::Always } else { Down::Short });
            }
            look_ahead(task, &pads.iter().map(|p| (p.position.vec(), p.net.0)).collect::<Vec<_>>());
            let rim = Rect::of(at.iter().map(|b| b.round())).grown((-pitch / 2.0) as Nm);
            pads.iter().filter(|p| rim.contains(p.position)).for_each(|p| lead_between(task, p.position.vec(), p.net.0, pitch, ball));
        }
    }
}

/// Remembers where laser vias may go down from the balls, on the layers below them.
fn look_ahead(task: &mut Task, balls: &[(Vec2, u32)]) {
    for &(at, net) in balls.iter().filter(|b| b.1 != 0) {
        let own = &task.nets[net as usize];
        let Some(top) = own.pins.iter().map(|&p| &task.pins[p as usize]).find(|p| p.center.round() == at.round()).map(|p| p.layers()) else { continue };
        let class = own.class;
        let from_here = task.shorts.iter().zip(&task.classes[class].shorts).filter(|(s, _)| s.kind == ecad_board::ViaKind::Micro && s.layers & top != 0);
        let (layers, width) = from_here.fold((0, 0.0f64), |(l, w), (s, size)| (l | s.layers & !top, w.max(size.width)));
        for l in (0..task.layers.len()).filter(|l| layers >> l & 1 == 1) {
            let gap = |c: usize| {
                let gap = task.gap_at([class, c], 1 << l, at);
                Gap { track: gap.via, via: gap.vias, ..gap }
            };
            let gaps: Vec<Gap> = (0..task.classes.len()).map(gap).collect();
            let known = task.gaps.iter().position(|g| *g == gaps).unwrap_or_else(|| {
                task.gaps.push(gaps);
                task.gaps.len() - 1
            });
            let solid = Arc::new(Solid::dot(at, width / 2.0));
            task.ahead.push(Thing { solid, layers: 1 << l, net, gaps: known as u32, stops_tracks: true, stops_vias: false, is_copper: false, is_area: false, around: None, spares: 0.0, only_small: false });
        }
    }
}

/// Lets the tracks of a ball that is not at the rim get so thin that they fit between two others. If not, all of them could only
/// go down, and soon there is no room for so many vias.
fn lead_between(task: &mut Task, at: Vec2, net: u32, pitch: f64, ball: f64) {
    /// To have a bit of room, if it is there. Few different widths need fewer maps.
    const EASE: f64 = 10_000.0;
    const STEP: f64 = 5_000.0;
    let own = &task.nets[net as usize];
    // Supplies have areas and need more than such a track.
    if own.power.is_some() || !own.planes.is_empty() {
        return;
    }
    let layers = own.pins.iter().map(|&p| &task.pins[p as usize]).find(|p| p.center.round() == at.round()).map_or(0, |p| p.layers());
    let beside = task.things.iter().filter(|t| t.is_copper && !t.is_area && t.net != net && t.layers & layers != 0 && t.solid.distance(at, 1.1 * pitch) < 1.1 * pitch);
    let gap = beside.map(|t| task.gap(t, own.class).track).fold(0.0, f64::max);
    let room = pitch - 2.0 * ball - 2.0 * gap;
    let class = &task.classes[own.class];
    let thin = |l: usize| (((room - EASE) / STEP).floor() * STEP).max(class.thinnest[l]);
    let neck = own.neck.iter().enumerate().map(|(l, &w)| if layers >> l & 1 == 1 && room >= class.thinnest[l] { w.min(thin(l)) } else { w }).collect();
    task.nets[net as usize].neck = neck;
}
