//! Pages of schematics and boards as people want them on paper.

use crate::{Color, Page, PageFrame, color};
use ecad_board::{Board, Layer};
use ecad_geom::{Pt, Rect, Vec2, round};
use ecad_project::{Frame, Paper};
use ecad_scene::{PageNames, Scene, Sheet, Surface};
use ecad_schematic::{Classes, Design};
use std::path::Path;

/// Room around a board, in millimetres.
const ROOM: f64 = 10.0;
const FRAME: Color = [0.35, 0.35, 0.35, 1.0];
/// Paper from A4 up, the short side first.
const PAPERS: [(f64, f64); 5] =
    [(210.0, 297.0), (297.0, 420.0), (420.0, 594.0), (594.0, 841.0), (841.0, 1189.0)];

#[derive(Debug, Clone, Copy)]
pub struct Style {
    /// Everything in black, without filled areas on schematics.
    pub is_black: bool,
    /// 1 for the true size.
    pub scale: f64,
}

/// Sheet `i` of a design. `wanted` are all sheets that are printed, for the links between them.
pub fn sheet<'a>(
    design: &Design,
    classes: &Classes,
    i: usize,
    scene: &'a Scene,
    paints: impl IntoIterator<Item = (Surface, Color)>,
    wanted: &[usize],
    style: Style,
) -> Page<'a> {
    let (own, page) = (&design.sheets[i], design.page(i));
    let is_fill = |s: Surface| matches!(s, Surface::Ink(i, _) if i.is_fill());
    let paints = paints.into_iter().filter(|(s, _)| !style.is_black || !is_fill(*s));
    let black =
        |(s, c): (Surface, Color)| (s, if style.is_black { [0.0, 0.0, 0.0, c[3]] } else { c });
    let size = page.paper.size;
    let links = design.sheets.iter().enumerate().filter_map(|(n, s)| {
        let (parent, symbol) = s.parent?;
        let to = wanted.iter().position(|w| *w == n)?;
        let symbol = page.sheets.get(symbol).filter(|_| parent == i)?;
        Some((Rect::of([symbol.at, symbol.at + symbol.size]), to))
    });
    let name = if own.own_name.is_empty() { "Root" } else { &own.own_name };
    Page {
        scene,
        paints: paints.map(black).collect(),
        paper: None,
        area: Rect {
            min: Pt::default(),
            max: Pt { x: round(size.x * 1e6), y: round(size.y * 1e6) },
        },
        scale: style.scale,
        flipped: false,
        title: format!("{} {name}", own.number),
        depth: own.depth,
        words: ecad_scene::page_words(design, classes, i),
        links: links.collect(),
        frame: None,
    }
}

/// What the makers of the board call a layer, or else its usual name.
fn name_of(board: &Board, layer: Layer) -> String {
    let own = board.layers.iter().find(|l| l.layer == layer).and_then(|l| l.user_name.clone());
    own.unwrap_or_else(|| layer.name())
}

/// One page with these layers of a board, the last on top.
pub fn layers<'a>(board: &Board, scene: &'a Scene, set: &[Layer], flipped: bool, style: Style) -> Page<'a> {
    let mut surfaces: Vec<Surface> = set.iter().map(|l| Surface::Layer(*l)).collect();
    if let Some(last) = set.iter().rposition(|l| l.is_copper()) {
        surfaces.splice(last + 1..last + 1, [Surface::PlatedHoles, Surface::BareHoles]);
    }
    let paint = |s: Surface| {
        let is_layer = matches!(s, Surface::Layer(_));
        (s, if style.is_black && is_layer { [0.0, 0.0, 0.0, 1.0] } else { color(s) })
    };
    let names: Vec<String> = set.iter().map(|l| name_of(board, *l)).collect();
    Page {
        scene,
        paints: surfaces.into_iter().map(paint).collect(),
        paper: None,
        area: around(scene.bounds, style.scale),
        scale: style.scale,
        flipped,
        title: names.join(", "),
        depth: 0,
        words: Vec::new(),
        links: Vec::new(),
        frame: None,
    }
}

/// A page for each layer that has something on it, with the edge of the board.
pub fn each_layer<'a>(board: &Board, scene: &'a Scene, back: bool, style: Style) -> Vec<Page<'a>> {
    let has = |l: &Layer| {
        let sheet = scene.sheet(Surface::Layer(*l));
        sheet.is_some_and(|s: &Sheet| !s.bars.is_empty() || !s.indices.is_empty())
    };
    let mut all: Vec<Layer> = board.layers.iter().map(|l| l.layer).filter(has).collect();
    // From the front to the back, and then what is not made of copper.
    all.sort_by_key(|l| (l.copper_depth().unwrap_or(u8::MAX as _), l.index()));
    let all = all.into_iter().filter(|l| *l != Layer::EDGE);
    let page = |l: Layer| {
        // Layers of the back are drawn as one sees them, so that their text can be read.
        let page = layers(board, scene, &[l, Layer::EDGE], back || l.name().starts_with("B."), style);
        Page { title: name_of(board, l), ..page }
    };
    all.map(page).collect()
}

/// Puts pages of a board on its own paper, with the frame and title block that its project names.
pub fn framed<'a>(board: &Board, pages: Vec<Page<'a>>, is_black: bool) -> Vec<Page<'a>> {
    let folder = board.path.parent().unwrap_or(Path::new(""));
    let frame = Frame::load(&board.project.board_frame, folder, &board.project, &[&board.doc]);
    let color = if is_black { [0.0, 0.0, 0.0, 1.0] } else { FRAME };
    let count = pages.len();
    let on = |(i, page): (usize, Page<'a>)| {
        let title = page.title.as_str();
        let name = PageNames { layer: title, sheet: title, number: i + 1, count };
        let (area, larger) = on_paper(&page, board.paper.size);
        let (scene, words) = match larger {
            None => ecad_scene::build_board_frame(board, &frame, name),
            Some(paper) => {
                let mut board = board.clone();
                board.paper = paper;
                ecad_scene::build_board_frame(&board, &frame, name)
            }
        };
        Page { frame: Some(PageFrame { scene, color, words }), area, ..page }
    };
    pages.into_iter().enumerate().map(on).collect()
}

/// Where all that is drawn on some surfaces lies.
fn bounds(scene: &Scene, on: impl Fn(Surface) -> bool) -> Rect {
    let of = |s: &Sheet| {
        let corners = Rect::of(s.vertices.iter().map(|v| Pt { x: v.at[0], y: v.at[1] }));
        s.bars.iter().fold(corners, |r, b| r.union(b.bounds()))
    };
    scene.sheets.iter().filter(|s| on(s.surface)).map(of).fold(Rect::EMPTY, Rect::union)
}

/// The part of the scene that a paper shows, and a larger paper if there has to be one. What is drawn
/// stays where it is on the paper, also if it is turned over. If it does not fit there, it goes to
/// the middle. If it is too large for that because of notes beside the board, the board counts, and
/// pages with something of those get a place and a paper of their own: nothing is ever cut off.
fn on_paper(page: &Page, paper: Vec2) -> (Rect, Option<Paper>) {
    let (scale, all) = (page.scale, page.scene.bounds);
    let room = [paper.x, paper.y].map(|v| v * 1e6 / scale);
    let has_room = |r: Rect| {
        let (w, h) = r.size();
        w as f64 <= room[0] && h as f64 <= room[1]
    };
    let edge = bounds(page.scene, |s| s == Surface::Layer(Layer::EDGE));
    let about = if has_room(all) || edge.is_empty() { all } else { edge };
    let area = placed(about, room, scale, page.flipped);
    let own = bounds(page.scene, |s| page.paints.iter().any(|p| p.0 == s));
    if own.is_empty() || (area.contains(own.min) && area.contains(own.max)) {
        return (area, None);
    }
    if has_room(own) {
        return (placed(own, room, scale, page.flipped), None);
    }
    let area = around(own, scale);
    let (w, h) = area.size();
    let size = Vec2::new(w as f64 * scale / 1e6, h as f64 * scale / 1e6);
    let same = |(short, long): &(f64, f64)| {
        (size.x.min(size.y) - short).abs() < 0.1 && (size.x.max(size.y) - long).abs() < 0.1
    };
    let name = PAPERS.iter().position(same).map_or("User".to_owned(), |i| format!("A{}", 4 - i));
    (area, Some(Paper { name, size }))
}

/// What a paper with this room shows if `drawn` lies on it.
fn placed(drawn: Rect, room: [f64; 2], scale: f64, flipped: bool) -> Rect {
    let along = |min: i32, max: i32, paper: f64, flipped: bool| {
        let middle = (f64::from(min) + f64::from(max)) / 2.0;
        let fits = scale == 1.0 && min >= 0 && f64::from(max) <= paper;
        let at = if fits { middle } else { paper / 2.0 };
        let start = middle - if flipped { paper - at } else { at };
        (round(start), round(start + paper))
    };
    let (x, y) = (
        along(drawn.min.x, drawn.max.x, room[0], flipped),
        along(drawn.min.y, drawn.max.y, room[1], false),
    );
    Rect { min: Pt { x: x.0, y: y.0 }, max: Pt { x: x.1, y: y.1 } }
}

/// The scale at which something fills an A4 page.
pub fn filling(area: Rect) -> f64 {
    let (w, h) = area.size();
    let (short, long) = (w.min(h) as f64 / 1e6, w.max(h) as f64 / 1e6);
    let room = |side: f64| side - 2.0 * ROOM;
    let scale = (room(PAPERS[0].0) / short).min(room(PAPERS[0].1) / long);
    if scale.is_finite() { scale } else { 1.0 }
}

/// The smallest paper with room for all of it, which lies in the middle.
pub(crate) fn around(area: Rect, scale: f64) -> Rect {
    let (w, h) = area.size();
    let mm = |v: i64| v as f64 / 1e6 * scale + 2.0 * ROOM;
    let (w, h) = (mm(w), mm(h));
    // What fills a page may be a little larger by rounding.
    let fits = |(short, long): &(f64, f64)| w.min(h) <= *short + 0.01 && w.max(h) <= *long + 0.01;
    let paper = PAPERS.into_iter().find(fits).unwrap_or((w.min(h), w.max(h)));
    let (w, h) = if w > h { (paper.1, paper.0) } else { paper };
    let middle = |a: i32, b: i32| (f64::from(a) + f64::from(b)) / 2.0;
    let (x, y) = (middle(area.min.x, area.max.x), middle(area.min.y, area.max.y));
    let half = |v: f64| v / 2.0 / scale * 1e6;
    let at = |sign: f64| Pt { x: round(x + sign * half(w)), y: round(y + sign * half(h)) };
    Rect { min: at(-1.0), max: at(1.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pages of a board of 160 x 230 mm on A3, `left` of which begins there, and a note that ends
    /// at `end`.
    fn pages(left: i32, end: i32) -> Vec<(String, Rect, bool)> {
        let right = left + 160;
        let text = format!(
            r#"(kicad_pcb (version 20260710) (paper "A3" portrait)
            (layers (0 "F.Cu" signal "Top Layer") (2 "B.Cu" signal) (17 "Dwgs.User" user) (25 "Edge.Cuts" user))
            (gr_rect (start {left} 90) (end {right} 320) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts"))
            (segment (start {left} 100) (end {right} 100) (width 0.2) (layer "F.Cu") (net 0))
            (gr_line (start {left} 20) (end {end} 20) (stroke (width 0.1) (type solid)) (layer "Dwgs.User")))"#
        );
        let board = Board::parse(text).unwrap();
        let scene = ecad_scene::build(&board);
        let all = each_layer(&board, &scene, false, Style { is_black: false, scale: 1.0 });
        let is_whole = |p: &Page| {
            let own = bounds(p.scene, |s| p.paints.iter().any(|q| q.0 == s));
            p.area.contains(own.min) && p.area.contains(own.max)
        };
        framed(&board, all, false).into_iter().map(|p| (p.title.clone(), p.area, is_whole(&p))).collect()
    }

    fn mm(r: Rect) -> [i64; 4] {
        [r.min.x, r.min.y, r.max.x, r.max.y].map(|v| (f64::from(v) / 1e6).round() as i64)
    }

    #[test]
    fn nothing_is_cut_off() {
        // It is on its paper.
        assert!(pages(20, 280).iter().all(|(_, area, whole)| *whole && mm(*area) == [0, 0, 297, 420]));
        // Half of it is beside its paper: the board goes to the middle, a wide note gets a wider paper.
        let found = pages(-80, 350);
        assert_eq!(found.len(), 2);
        assert_eq!((&*found[0].0, &*found[1].0), ("Top Layer", "Dwgs.User"), "as the board names them");
        assert!(found.iter().all(|p| p.2), "{found:?}");
        assert_eq!(mm(found[0].1)[0], -149);
        assert_eq!(mm(found[1].1)[2] - mm(found[1].1)[0], 594);
    }
}
