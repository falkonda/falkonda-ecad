//! The sheet about what can be bent: where it is flexible and what is left of it there, where it is bent and how,
//! and the plates that are glued on.

use crate::facts::{About, mm, of};
use crate::plate::{self, View, bounds, edge, laid, size};
use crate::sheet::{HAIR, LETTER, P2, Sheet, THICK, THIN};
use crate::table::{Notes, Table};
use ecad_board::{Board, Layer};
use ecad_flex::{Area, Flex};
use ecad_geom::{Nm, Pt, Rect};
use ecad_poly::PolySet;
use ecad_scene::Stand;

/// Between the lines that fill an area, in millimetres on the paper.
const FINE: f64 = 2.5;

/// `None` for a board that is rigid all over.
pub fn draw(board: &Board, about: &About, of: [usize; 2]) -> Option<Sheet> {
    let flex = Flex::of(board);
    if flex.is_none() {
        return None;
    }
    let edge = edge(board);
    let bounds = bounds(board, &edge);
    let tables = tables(board, &flex, bounds);
    let notes = Notes(notes(&flex));
    let (mut s, v) = laid("Flexible parts, seen from the front", about, bounds, &tables, &notes, of);
    for a in flex.areas.iter().filter(|a| a.node.is_some()) {
        fill(&mut s, &v, &a.area, 45.0, 2.0 * FINE);
        a.area.rings().for_each(|r| s.canvas.ring(&v.all(r), THIN));
    }
    for t in &flex.stiffeners {
        fill(&mut s, &v, &t.area, -45.0, FINE);
        t.area.rings().for_each(|r| s.canvas.ring(&v.all(r), THIN));
        let r = Rect::of(t.area.rings().flatten().copied());
        let [a, b] = [v.at(r.min.vec()), v.at(r.max.vec())];
        s.canvas.text(&t.name(), [(a[0] + b[0]) / 2.0, b[1] + LETTER], Stand::middle(LETTER));
    }
    for line in &edge {
        s.canvas.line(&v.all(line), THICK);
    }
    for b in &flex.bends {
        s.canvas.ring(&v.all(&b.drawn), HAIR);
        // A little longer than the board is wide, so that its name has room.
        let [a, z] = b.line.map(|p| v.at(p.vec()));
        let long = f64::hypot(z[0] - a[0], z[1] - a[1]).max(1e-6);
        let way = [(z[0] - a[0]) / long, (z[1] - a[1]) / long];
        let beyond = |p: P2, by: f64| [p[0] + way[0] * by, p[1] + way[1] * by];
        dashed(&mut s, beyond(a, -4.0), beyond(z, 4.0));
        let top = if a[1] < z[1] || (a[1] == z[1] && a[0] > z[0]) { beyond(a, -4.0) } else { beyond(z, 4.0) };
        let is_level = way[1].abs() < 0.3;
        let (at, stand) = if is_level { ([top[0] + 1.0, top[1]], Stand::left(LETTER)) } else { ([top[0], top[1] - LETTER], Stand::middle(LETTER)) };
        s.canvas.text(&b.name(), at, stand);
    }
    if !edge.is_empty() {
        plate::sizes(&mut s, &v, bounds);
    }
    Some(s)
}

/// Long and short in turn, as lines in the middle of something are drawn.
fn dashed(s: &mut Sheet, a: P2, b: P2) {
    let long = f64::hypot(b[0] - a[0], b[1] - a[1]);
    let at = |d: f64| [a[0] + (b[0] - a[0]) * d / long, a[1] + (b[1] - a[1]) * d / long];
    let (mut from, mut is_long) = (0.0, true);
    while from < long {
        let to = (from + if is_long { 4.0 } else { 0.8 }).min(long);
        s.canvas.line(&[at(from), at(to)], THIN);
        (from, is_long) = (to + 1.0, !is_long);
    }
}

/// Fills an area with thin lines at an angle.
fn fill(s: &mut Sheet, v: &View, area: &PolySet, angle: f64, step: f64) {
    let (sin, cos) = angle.to_radians().sin_cos();
    let turned = |p: P2| [p[0] * cos + p[1] * sin, p[1] * cos - p[0] * sin];
    let back = |p: P2| [p[0] * cos - p[1] * sin, p[0] * sin + p[1] * cos];
    let rings: Vec<Vec<P2>> = area.rings().map(|r| v.all(r).into_iter().map(turned).collect()).collect();
    let all = || rings.iter().flatten().map(|p| p[1]);
    let (low, high) = (all().fold(f64::INFINITY, f64::min), all().fold(f64::NEG_INFINITY, f64::max));
    if !low.is_finite() {
        return;
    }
    let mut y = (low / step).floor() * step + step / 2.0;
    while y < high {
        let mut cuts: Vec<f64> = Vec::new();
        for r in &rings {
            for (i, a) in r.iter().enumerate() {
                let b = r[(i + 1) % r.len()];
                if (a[1] <= y) != (b[1] <= y) {
                    cuts.push(a[0] + (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]));
                }
            }
        }
        cuts.sort_by(f64::total_cmp);
        for pair in cuts.chunks_exact(2) {
            s.canvas.line(&[back([pair[0], y]), back([pair[1], y])], HAIR);
        }
        y += step;
    }
}

fn layer_name(board: &Board, l: Layer) -> String {
    let def = board.layers.iter().find(|d| d.layer == l);
    def.and_then(|d| d.user_name.clone()).unwrap_or_else(|| l.name())
}

/// What is left of the board in areas that are made alike.
fn layers(board: &Board, flex: &Flex, areas: &[&Area]) -> Option<Table> {
    let first = areas.first()?;
    let layup = first.layup.as_ref()?;
    let place = |l: &Layer| flex.sheets.iter().position(|s| s.layer == Some(*l));
    let (from, to) = (place(first.kept.first()?)?, place(first.kept.last()?)?);
    let mut rows = Vec::new();
    let film = |side: &str| vec![String::new(), format!("Film, {side}"), "Coverlay".to_owned(), String::new()];
    if first.node.is_some() {
        rows.push(film("front"));
    }
    let mut number = flex.sheets[..from].iter().filter(|s| s.layer.is_some_and(Layer::is_copper)).count();
    for s in &flex.sheets[from..=to] {
        number += usize::from(s.layer.is_some());
        rows.push(vec![
            if s.layer.is_some() { number.to_string() } else { String::new() },
            s.layer.map_or(String::new(), |l| layer_name(board, l)),
            if s.material.is_empty() && s.layer.is_some() { "Copper".to_owned() } else { s.material.clone() },
            mm(of(s.thickness)),
        ]);
    }
    if first.node.is_some() {
        rows.push(film("back"));
    }
    rows.push(vec![String::new(), "All of it".to_owned(), "with the film that covers it".to_owned(), mm(of(layup.thickness))]);
    let names: Vec<String> = areas.iter().map(|a| a.name()).collect();
    Some(Table { title: format!("{}, from the front", names.join(", ")), head: vec!["", "Layer", "Made of", "Thick"], rows })
}

fn tables(board: &Board, flex: &Flex, bounds: Rect) -> Vec<Table> {
    let mut out = Vec::new();
    let mut done: Vec<&[Layer]> = Vec::new();
    for a in &flex.areas {
        if !done.contains(&&a.kept[..]) {
            done.push(&a.kept);
            let same: Vec<&Area> = flex.areas.iter().filter(|b| b.kept == a.kept).collect();
            out.extend(layers(board, flex, &same));
        }
    }
    // From the lower left corner, as on the first sheet.
    let at = |p: Pt| [mm(of(p.x) - of(bounds.min.x)), mm(of(bounds.max.y) - of(p.y))];
    if !flex.bends.is_empty() {
        let row = |b: &ecad_flex::Bend| {
            let [a, z] = b.line.map(at);
            let side = if b.way.angle < 0.0 { "back" } else { "front" };
            vec![
                b.name(),
                format!("{}°", mm(b.way.angle.abs())),
                side.to_owned(),
                mm(of(b.radius)),
                format!("{}, {}", a[0], a[1]),
                format!("{}, {}", z[0], z[1]),
                if b.way.moves { "again and again" } else { "once" }.to_owned(),
            ]
        };
        out.push(Table {
            title: "Bends, from the lower left corner".to_owned(),
            head: vec!["Name", "Angle", "Towards", "Radius inside", "From", "To", "Bent"],
            rows: flex.bends.iter().map(row).collect(),
        });
    }
    if !flex.stiffeners.is_empty() {
        let row = |t: &ecad_flex::Stiffener| {
            let r = Rect::of(t.area.rings().flatten().copied());
            let [w, h] = size(r);
            let corner = at(Pt { x: r.min.x, y: r.max.y });
            let film: Option<Nm> = flex.areas.iter().find(|a| touches(&a.area, &t.area)).and_then(|a| Some(a.layup.as_ref()?.thickness));
            vec![
                t.name(),
                if t.side == Layer::B_CU { "back" } else { "front" }.to_owned(),
                t.material.name().to_owned(),
                mm(of(t.thickness)),
                film.map_or(String::new(), |f| mm(of(f + t.thickness))),
                format!("{} × {}", mm(w), mm(h)),
                format!("{}, {}", corner[0], corner[1]),
            ]
        };
        out.push(Table {
            title: "Stiffeners, from the lower left corner".to_owned(),
            head: vec!["Name", "Side", "Made of", "Thick", "With film", "Size", "Corner"],
            rows: flex.stiffeners.iter().map(row).collect(),
        });
    }
    out
}

fn touches(a: &PolySet, b: &PolySet) -> bool {
    let mut both = a.clone();
    both.intersect(b);
    !both.is_empty()
}

fn notes(flex: &Flex) -> Vec<String> {
    let mut out = Vec::new();
    if flex.areas.iter().any(|a| a.node.is_some()) {
        out.push("Only the named layers go on through the flexible parts. The rigid material and all other layers end at their edge.".to_owned());
        out.push("The film that covers the copper reaches into the rigid part, as the factory needs it.".to_owned());
    } else {
        out.push("The whole board is flexible.".to_owned());
    }
    if !flex.bends.is_empty() {
        out.push("The board is delivered flat. Radius is the inside of the bend. A bend towards the front closes over the front.".to_owned());
    }
    let moving: Vec<String> = flex.bends.iter().filter(|b| b.way.moves).map(ecad_flex::Bend::name).collect();
    if !moving.is_empty() {
        let bend = if moving.len() == 1 { "bends" } else { "bend" };
        out.push(format!("{} {bend} again and again while the board is used. Rolled copper is needed there, with its grain across the bend.", moving.join(", ")));
    }
    if !flex.stiffeners.is_empty() {
        out.push("Each stiffener has a Gerber file of its own kind, named by side, material and thickness.".to_owned());
    }
    out
}
