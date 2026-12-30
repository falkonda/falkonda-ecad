//! Edges of areas that have no copper to be seen by: those not filled yet, and those that keep
//! things out.

use ecad_board::{Board, Layer, Zone};
use ecad_geom::{Pt, Rect, pt};
use ecad_scene::{Bar, Scene, Source, Surface};

const WIDTH: f64 = 150_000.0;
const TOLERANCE: f64 = 5_000.0;

/// Draws them into the scene, as shapes of their zones.
pub(crate) fn add(board: &Board, scene: &mut Scene) {
    // Those around a flexible part are made by themselves, and more lines there only confuse.
    let own = (0..).map(Source::Zone).zip(&board.zones);
    let mut wanted: Vec<(Source, &Zone)> = own.filter(|(_, z)| is_bare(z) && !ecad_flex::is_edge(&z.name)).collect();
    for (f, footprint) in (0..).zip(&board.footprints) {
        for (z, zone) in (0..).zip(&footprint.zones).filter(|(_, z)| is_bare(z)) {
            wanted.push((Source::FootprintZone { footprint: f, zone: z }, zone));
        }
    }
    if wanted.is_empty() {
        return;
    }
    let mut lines: Vec<(u32, &Zone)> = Vec::new();
    for (i, item) in (0..).zip(&scene.items) {
        if matches!(item.source, Source::Zone(_) | Source::FootprintZone { .. })
            && let Some((_, zone)) = wanted.iter().find(|(s, _)| *s == item.source)
        {
            lines.push((i, zone));
        }
    }
    // What a part keeps free may reach far beyond the board, such as around an antenna. Lines out
    // there look like stray copper, so they end at the board. A part beside it shows all of its own.
    let edge = scene.sheets.iter().find(|s| s.surface == Surface::Layer(Layer::EDGE));
    let edge = edge.map(|s| s.bars.iter().map(Bar::bounds).fold(Rect::EMPTY, Rect::union));
    let edge = edge.filter(|e| !e.is_empty());
    for sheet in &mut scene.sheets {
        let Surface::Layer(layer) = sheet.surface else { continue };
        let before = sheet.bars.len();
        for (item, zone) in lines.iter().filter(|(_, z)| z.layers.contains(layer)) {
            if zone.fills.iter().any(|f| f.layer == layer) {
                continue;
            }
            for ring in &zone.outline {
                let points = ring.flat(TOLERANCE);
                let ends = points.iter().copied().skip(1).chain(points.first().copied());
                let of_part = matches!(scene.items[*item as usize].source, Source::FootprintZone { .. });
                let within = edge.filter(|e| of_part && e.touches(&ring.bounds()));
                // A thin strip along the edge would look like a stray track.
                if within.is_some_and(|e| is_thin(e, ring.bounds())) {
                    continue;
                }
                let lines = points.iter().zip(ends).filter_map(|(a, b)| match within {
                    Some(edge) => cut(*a, b, edge),
                    None => Some((*a, b)),
                });
                let bars = lines.filter_map(|(a, b)| bar(a, b, *item));
                sheet.bars.extend(bars);
                // One's own are told from other lines by ticks inside.
                // Those of a part that bends have names on their own page.
                let is_flexible = ecad_flex::explain(&zone.name).is_some();
                if zone.keepout.is_some() && !of_part && !is_flexible {
                    sheet.bars.extend(ticks(&points).into_iter().filter_map(|(a, b)| bar(a, b, *item)));
                }
            }
        }
        if sheet.bars.len() > before {
            let new = sheet.bars[before..].iter().map(Bar::bounds);
            scene.bounds = new.fold(scene.bounds, Rect::union);
            // Shapes lie in the order of their items.
            sheet.bars.sort_by_key(|b| b.item);
        }
    }
}

/// The lines that [`add`] has drawn, as the layer and the item in the scene. They are no copper.
pub(crate) fn drawn(board: &Board, scene: &Scene) -> Vec<(Layer, u32)> {
    let mut out = Vec::new();
    for (i, item) in (0..).zip(&scene.items) {
        let zone = match item.source {
            Source::Zone(z) => &board.zones[z as usize],
            Source::FootprintZone { footprint, zone } => &board.footprints[footprint as usize].zones[zone as usize],
            _ => continue,
        };
        if is_bare(zone) {
            out.extend(zone.layers.iter().filter(|l| zone.fills.iter().all(|f| f.layer != *l)).map(|l| (l, i)));
        }
    }
    out
}

/// Whether hardly anything of an area is in the box.
fn is_thin(within: Rect, area: Rect) -> bool {
    let w = within.max.x.min(area.max.x) - within.min.x.max(area.min.x);
    let h = within.max.y.min(area.max.y) - within.min.y.max(area.min.y);
    f64::from(w.min(h)) < 2.0 * WIDTH
}

/// Short slanted lines from an outline inwards.
fn ticks(outline: &[Pt]) -> Vec<(Pt, Pt)> {
    let (w, h) = Rect::of(outline.iter().copied()).size();
    // Large areas get no more than small ones.
    let apart = (w.max(h) / 60).max(1_200_000);
    let long = (apart * 4 / 5) as i32;
    let on = |p: Pt| i64::from(p.x) + i64::from(p.y);
    let ends = outline.iter().map(|&p| on(p));
    let (Some(lo), Some(hi)) = (ends.clone().min(), ends.max()) else { return Vec::new() };
    let mut out = Vec::new();
    let mut at = lo + apart / 2;
    while at < hi {
        let mut hits: Vec<Pt> = Vec::new();
        for (i, &p) in outline.iter().enumerate() {
            let q = outline[(i + 1) % outline.len()];
            let (a, b) = (on(p) - at, on(q) - at);
            if (a < 0) != (b < 0) {
                let along = a as f64 / (a - b) as f64;
                hits.push((p.vec() + (q.vec() - p.vec()).scaled(along)).round());
            }
        }
        hits.sort_by_key(|p| p.x);
        for pair in hits.chunks_exact(2) {
            let (a, b) = (pair[0], pair[1]);
            if b.x - a.x <= 2 * long {
                out.push((a, b));
            } else {
                out.push((a, pt(a.x + long, a.y - long)));
                out.push((pt(b.x - long, b.y + long), b));
            }
        }
        at += apart * 2;
    }
    out
}

/// The part of a line that is in the box.
fn cut(a: Pt, b: Pt, within: Rect) -> Option<(Pt, Pt)> {
    let ends = [a, b].map(|p| [(p.x - within.min.x) as f64, (p.y - within.min.y) as f64]);
    let (w, h) = within.size();
    let [a, b] = crate::loose::clipped(ends, [w as f64, h as f64])?
        .map(|[x, y]| pt(within.min.x + x.round() as i32, within.min.y + y.round() as i32));
    Some((a, b))
}

fn is_bare(z: &Zone) -> bool {
    z.keepout.is_some() || z.layers.iter().any(|l| z.fills.iter().all(|f| f.layer != l))
}

fn bar(a: Pt, b: Pt, item: u32) -> Option<Bar> {
    let (dx, dy) = (b.x as f64 - a.x as f64, b.y as f64 - a.y as f64);
    let length = dx.hypot(dy);
    if length == 0.0 {
        return None;
    }
    let grow = 0.5 * (1.0 + WIDTH / length);
    let middle = |a: i32, b: i32| ((a as i64 + b as i64) / 2) as i32;
    Some(Bar {
        center: [middle(a.x, b.x), middle(a.y, b.y)],
        along: [(dx * grow) as f32, (dy * grow) as f32],
        across: (WIDTH / 2.0) as f32,
        radius: (WIDTH / 2.0) as f32,
        item,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(at: f64) -> Vec<Rect> {
        let kept = r#"(zone (net 0) (net_name "") (layers "F.Cu") (hatch edge 0.5) (connect_pads (clearance 0))
          (min_thickness 0.25) (keepout (tracks not_allowed) (vias not_allowed) (pads not_allowed)
          (copperpour not_allowed) (footprints allowed)) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5))
          (polygon (pts (xy 5 15) (xy 15 15) (xy 15 30) (xy 5 30))))"#;
        let layers = r#"(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))"#;
        let edge = r#"(gr_rect (start 0 0) (end 20 20) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts"))"#;
        // The file holds the area at its place on the board.
        let kept = [("15 15", 15.0), ("15 30", 30.0), ("5 15", 15.0), ("5 30", 30.0)]
            .iter()
            .fold(kept.to_owned(), |k, (p, y)| {
                let x = p.split(' ').next().unwrap();
                k.replace(&format!("(xy {p})"), &format!("(xy {x} {})", y + at))
            });
        let part = format!(r#"(footprint "x" (layer "F.Cu") (at 0 0) {kept})"#);
        let text = format!("(kicad_pcb (version 20260710) {layers} {edge} {part})");
        let doc = crate::document::Document::new("a.kicad_pcb".into(), Board::parse(text).unwrap());
        let sheet = doc.scene.sheet(Surface::Layer(Layer::F_CU)).unwrap();
        sheet.bars.iter().map(Bar::bounds).collect()
    }

    #[test]
    fn ticks_stay_inside() {
        let mm = |x: i32, y: i32| pt(x * 1_000_000, y * 1_000_000);
        // Two rooms and a narrow way between them.
        let area = [mm(0, 0), mm(10, 0), mm(10, 4), mm(20, 4), mm(20, 0), mm(30, 0), mm(30, 10), mm(20, 10), mm(20, 5), mm(10, 5), mm(10, 10), mm(0, 10)];
        let found = ticks(&area);
        assert!(found.len() > 30, "{}", found.len());
        for (a, b) in found {
            let m = pt((a.x + b.x) / 2, (a.y + b.y) / 2);
            assert!(!(10_000_000..=20_000_000).contains(&m.x) || (4_000_000..=5_000_000).contains(&m.y), "{a:?} {b:?}");
            assert!((0..=30_000_000).contains(&m.x) && (0..=10_000_000).contains(&m.y));
        }
    }

    #[test]
    fn what_a_part_keeps_free_ends_at_the_board() {
        let found = lines(0.0);
        assert_eq!(found.len(), 3, "the line below the board is gone");
        assert!(found.iter().all(|r| r.max.y < 20_200_000), "{found:?}");
        // An antenna that hangs over the edge leaves nothing on the board.
        assert_eq!(lines(4.95).len(), 0);
        // Beside the board it is whole.
        assert_eq!(lines(30.0).len(), 4);
    }
}
