//! Cuts tracks at the borders of areas with rules of their own. Such a rule holds for the whole of a track that reaches into
//! its area, however far away the rest is, so what lies along the rest may be too close for it.

use crate::solid::Solid;
use crate::task::{SLACK, Task};
use crate::{Copper, NewTrack};
use ecad_board::{Board, Track};
use ecad_geom::{Nm, Rect};
use ecad_rules::{Item, Kind, Rules};
use ecad_shape::{Places, Tree};
use ecad_shape::item::Outlines;
use rayon::prelude::*;

/// Cuts those that keep more rules in several pieces.
pub fn at_areas(task: &Task, board: &Board, rules: &Rules, copper: &mut Copper) {
    if task.named.is_empty() {
        return;
    }
    let mut with = board.clone();
    if copper.add_to(&mut with).is_err() {
        return;
    }
    // The most that anything stays away from tracks.
    let reach = task.gaps.iter().flatten().chain(task.all_between()).map(|g| g.track).filter(|g| g.is_finite()).fold(0.0, f64::max);
    let (places, outlines) = (Places::new(&with), Outlines::new(&with, rules));
    let checker = rules.on(&with, &places);
    let items: Vec<Item<'_>> = Item::all(&with).filter(|i| matches!(i, Item::Track(_) | Item::Via(_) | Item::Pad(..)) && i.is_on_copper(&with)).collect();
    let bounds = |i: Item<'_>| task.layers.iter().map(|&l| outlines.shape(i, l).bounds()).fold(Rect::EMPTY, Rect::union);
    let tree = Tree::new(&items.iter().map(|&i| bounds(i)).collect::<Vec<_>>());
    // How many things are too close to a track.
    let faults = |t: &NewTrack| -> usize {
        let (a, b, half) = (t.a.vec(), t.b.vec(), t.width as f64 / 2.0);
        let track = Track { node: with.doc.root(), start: t.a, end: t.b, mid: None, width: t.width, layer: t.layer, net: t.net, locked: false, mask_opening: false, mask_margin: None };
        let mut count = 0;
        tree.visit(&Rect::of([t.a, t.b]).grown(t.width / 2 + reach as Nm), |i| {
            let item = items[i];
            if item.net() != Some(t.net) && item.layers(&with).contains(t.layer) {
                let gap = checker.eval(Kind::Clearance, Item::Track(&track), Some(item), Some(t.layer)).map_or(0, |l| l.min());
                let need = half + gap as f64;
                count += (Solid::of(&outlines.shape(item, t.layer)).distance_to_line(a, b, need) < need - SLACK) as usize;
            }
            true
        });
        count
    };
    let cut = |t: &NewTrack| -> Vec<NewTrack> {
        let pieces = pieces(task, t);
        let is_better = pieces.len() > 1 && {
            let whole = faults(t);
            if std::env::var_os("SHOWCUT").is_some() { eprintln!("{:?} {:?}: {} faults, pieces {:?}", t.a, t.b, whole, pieces.iter().map(|p| (p.a, p.b, faults(p))).collect::<Vec<_>>()); }
            whole > 0 && pieces.iter().map(&faults).sum::<usize>() < whole
        };
        if is_better { pieces } else { vec![t.clone()] }
    };
    copper.tracks = copper.tracks.par_iter().flat_map_iter(cut).collect();
}

/// The parts of a track that reach into areas, and those that do not.
fn pieces(task: &Task, t: &NewTrack) -> Vec<NewTrack> {
    const STEP: f64 = 50_000.0;
    /// As far as the parts outside are from the areas at least.
    const AWAY: f64 = 2_000.0;
    let Some(layer) = task.layers.iter().position(|&l| l == t.layer) else { return vec![t.clone()] };
    let (a, b, half) = (t.a.vec(), t.b.vec(), t.width as f64 / 2.0);
    let bounds = Rect::of([t.a, t.b]).grown(t.width);
    let areas: Vec<&Solid> = task.named.iter().filter(|z| z.0 >> layer & 1 == 1 && z.1.bounds.touches(&bounds)).map(|z| &*z.1).collect();
    let at = |part: f64| a + (b - a).scaled(part);
    let which = |part: f64| -> Vec<bool> { areas.iter().map(|z| z.distance(at(part), half + 2.0 * AWAY) < half + AWAY).collect() };
    let count = ((b - a).length() / STEP).ceil().max(1.0) as usize;
    let mut last = which(0.0);
    let mut points = vec![t.a];
    for i in 1..=count {
        let here = which(i as f64 / count as f64);
        if here == last {
            continue;
        }
        let (mut low, mut high) = ((i - 1) as f64 / count as f64, i as f64 / count as f64);
        for _ in 0..12 {
            let middle = (low + high) / 2.0;
            if which(middle) == last { low = middle } else { high = middle }
        }
        points.push(at((low + high) / 2.0).round());
        last = here;
    }
    points.push(t.b);
    points.dedup();
    points.windows(2).map(|p| NewTrack { a: p[0], b: p[1], ..t.clone() }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ecad_board::{Layer, NetId};
    use ecad_geom::Pt;
    use ecad_rules::Settings;

    #[test]
    fn only_the_part_in_an_area_keeps_its_rules() {
        let text = r#"(kicad_pcb (version 20260710) (generator "x")
            (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
            (gr_rect (start 0 0) (end 20 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts"))
            (zone (layer "F.Cu") (uuid "area") (name "CHIP") (hatch edge 0.5) (keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed))
            (polygon (pts (xy 8 8) (xy 12 8) (xy 12 12) (xy 8 12))))
            (footprint "P" (layer "F.Cu") (uuid "f") (at 3 11) (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net "B") (uuid "p")))
            (footprint "Q" (layer "F.Cu") (uuid "g") (at 1 1) (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net "A") (uuid "q")))
            (footprint "Q" (layer "F.Cu") (uuid "h") (at 19 1) (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net "A") (uuid "r"))))"#;
        let board = Board::parse(text).unwrap();
        let rule = r#"(version 1) (rule chip (condition "A.intersectsArea('CHIP') || B.intersectsArea('CHIP')") (constraint clearance (min 0.5mm)))"#;
        let rules = Rules::new(&board, Settings::of(&board), Some(rule), &Places::new(&board));
        let task = Task::new(&board, &rules, &Places::new(&board));
        let net = NetId(board.nets.iter().position(|n| n == "A").unwrap() as u32);
        let at = |x: Nm, y: Nm| Pt { x: x * 1_000, y: y * 1_000 };
        let cut = |y: Nm| {
            let mut copper = Copper::default();
            copper.tracks.push(NewTrack { a: at(1_000, y), b: at(10_000, y), width: 200_000, layer: Layer::F_CU, net });
            at_areas(&task, &board, &rules, &mut copper);
            copper.tracks.iter().map(|t| (t.a.x / 1_000, t.b.x / 1_000)).collect::<Vec<_>>()
        };
        // It is 0.25 mm away from a pad that is far from the area, and keeps the usual 0.2 mm.
        assert_eq!(cut(10_150), [(1_000, 7_898), (7_898, 10_000)]);
        // Nothing is near this one.
        assert_eq!(cut(9_000), [(1_000, 10_000)]);
    }
}
