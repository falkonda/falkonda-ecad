//! The board: its plugs lie where they meet those of the other one, and its edge and screw holes fit.
//!
//! Both boards have the same coordinates, as if one looked through them from above. A plug that is on the front of one
//! board is met by one on the back of the other.

use crate::{Pair, Size};
use ecad_board::{BLANK, Board, Edit, EditError, Footprint, Layer, PadKind};
use ecad_finish::Limit;
use ecad_geom::{Angle, MM, Nm, Pt, Rect, format_mm, pt};
use ecad_library::Libraries;
use ecad_outline::Path as Edge;
use ecad_poly::ring_contains;
use ecad_product::{By, is_contact};
use ecad_roles::{Kind, Roles};
use ecad_schematic::{Audience, Design, Nets};
use ecad_sexpr::{Doc, Kind as Token, NodeId};
use std::path::Path;

/// Pins may be this far beside each other.
const LOOSE: f64 = 0.15;
/// Room around the plugs of a board that is only as large as they need.
const MARGIN: Nm = 4 * MM;
/// Plugs that reach over so much of the other board want one of the same size.
const MOST: f64 = 0.6;

pub struct Laid {
    pub board: Board,
    pub notes: Vec<String>,
    pub doubts: Vec<String>,
    /// The least gap between copper and edge that the plugs leave, if it is less than usual, in millimetres.
    pub edge_gap: Option<f64>,
}

pub fn lay(schematic: &Path, path: &Path, other: Option<&Board>, name: &str, pairs: &[Pair], size: Size, libraries: &Libraries) -> Result<Laid, String> {
    let design = Design::load(schematic).map_err(|e| e.to_string())?;
    let mut board = Board::open_as(path, BLANK).map_err(|e| e.to_string())?;
    let parts = design.components(&Nets::new(&design), Audience::Board);
    let done = ecad_update::apply(&mut board, &parts, &design.variants(), libraries, &Default::default()).map_err(|e| e.to_string())?;
    let mut out = Laid { board, notes: Vec::new(), doubts: done.notes.iter().map(ToString::to_string).collect(), edge_gap: None };
    let plugged: Vec<&Pair> = pairs.iter().filter(|p| p.mate.by == By::Plugged && !p.mate.footprint.is_empty()).collect();
    if plugged.is_empty() {
        return Ok(out);
    }
    let Some(other) = other.filter(|b| plugged.iter().any(|p| b.footprint(&p.part.reference).is_some())) else {
        out.doubts.push(format!("{name} has no board yet, so the plugs don't lie where they meet. Begin again once it has one, or place them by hand"));
        return Ok(out);
    };
    let met: Vec<(&Footprint, &Pair)> = plugged.iter().filter_map(|p| Some((other.footprint(&p.part.reference)?, *p))).collect();
    // All of them look at the same side of the other board, that of most pins.
    let count = |side: Layer| met.iter().filter(|m| m.0.side == side).map(|m| m.0.pads.len()).sum::<usize>();
    let side = if count(Layer::B_CU) > count(Layer::F_CU) { Layer::B_CU } else { Layer::F_CU };
    let mut off = Vec::new();
    let mut turned = Vec::new();
    let laid = out.board.edit("Lay the plugs", |e| {
        for (there, pair) in &met {
            let is_through = there.pads.iter().any(|p| p.kind == PadKind::ThroughHole);
            if there.side != side && is_through && meet(e, there, &pair.reference, side)? {
                turned.push(there.reference().to_owned());
            } else if !meet(e, there, &pair.reference, there.side)? {
                off.push(pair.reference.clone());
            }
        }
        Ok(())
    });
    laid.map_err(|e: EditError| e.to_string())?;
    if off.is_empty() {
        let side = if side == Layer::B_CU { "The new board lies under" } else { "The plugs are on the back of the new board, which lies over" };
        out.notes.push(format!("{side} {name}, and every pin meets its own"));
    } else {
        out.doubts.push(format!("The pads of {} don't lie like those they meet. Look at the drawings of both plugs", off.join(", ")));
    }
    if !turned.is_empty() {
        let (are, them) = if turned.len() == 1 { ("is", "it") } else { ("are", "them") };
        out.doubts.push(format!("{} of {name} {are} drawn on the other side than the rest of its plugs. Solder {them} to the side of the new board", turned.join(", ")));
    }
    edge(&mut out, other, name, &met.iter().map(|m| m.0).collect::<Vec<_>>(), size).map_err(|e| e.to_string())?;
    Ok(out)
}

fn contacts(f: &Footprint) -> Vec<(&str, [f64; 2])> {
    let mm = |v: Nm| f64::from(v) / f64::from(MM);
    let mut out: Vec<(&str, [f64; 2])> = Vec::new();
    for p in f.pads.iter().filter(|p| p.kind != PadKind::Mechanical && is_contact(&p.number)) {
        if !out.iter().any(|o| o.0 == p.number) {
            let at = p.position;
            out.push((&p.number, [mm(at.x), mm(at.y)]));
        }
    }
    out
}

fn middle(all: impl Iterator<Item = [f64; 2]>) -> [f64; 2] {
    let (mut sum, mut n) = ([0.0; 2], 0.0);
    for p in all {
        sum = [sum[0] + p[0], sum[1] + p[1]];
        n += 1.0;
    }
    sum.map(|v| v / f64::max(n, 1.0))
}

/// Turns and moves a plug so that its pads lie on those of the other board. Tells whether they do. `towards` is
/// the side of the other board that it looks at.
fn meet(e: &mut Edit, there: &Footprint, reference: &str, towards: Layer) -> Result<bool, EditError> {
    let node = |e: &Edit| e.board().footprint(reference).map(|f| (f.node, f.transform.translate, f.side));
    let Some((own, at, side)) = node(e) else { return Ok(false) };
    if side == towards {
        e.flip(&[own], at)?;
        e.refresh();
    }
    let pairs = |e: &Edit| -> Vec<([f64; 2], [f64; 2])> {
        let Some(f) = e.board().footprint(reference) else { return Vec::new() };
        let own = contacts(f);
        let to = contacts(there);
        own.iter().filter_map(|(n, p)| Some((*p, to.iter().find(|t| t.0 == *n)?.1))).collect()
    };
    let all = pairs(e);
    if all.is_empty() || all.len() != contacts(there).len() {
        return Ok(false);
    }
    let (from, to) = (middle(all.iter().map(|p| p.0)), middle(all.iter().map(|p| p.1)));
    // The turn that brings them closest, in quarters of that of the other plug.
    let (mut c, mut s) = (0.0, 0.0);
    for (p, q) in &all {
        let (p, q) = ([p[0] - from[0], p[1] - from[1]], [q[0] - to[0], q[1] - to[1]]);
        c += p[0] * q[0] + p[1] * q[1];
        // Counterclockwise on the screen, where y goes down.
        s += p[1] * q[0] - p[0] * q[1];
    }
    let turn = (s.atan2(c).to_degrees() * 100.0).round() / 100.0;
    if turn.abs() > 0.05 {
        e.rotate(&[own], at, Angle(turn))?;
        e.refresh();
    }
    let all = pairs(e);
    let (from, to) = (middle(all.iter().map(|p| p.0)), middle(all.iter().map(|p| p.1)));
    let by = [to[0] - from[0], to[1] - from[1]];
    let nm = |v: f64| (v * 1000.0).round() as Nm * (MM / 1000);
    e.translate(&[own], pt(nm(by[0]), nm(by[1])))?;
    e.set_locked(own, true)?;
    e.refresh();
    Ok(all.iter().all(|(p, q)| (p[0] + by[0] - q[0]).hypot(p[1] + by[1] - q[1]) < LOOSE))
}

/// The edge of the new board, and the screw holes that it shares.
fn edge(out: &mut Laid, other: &Board, name: &str, plugs: &[&Footprint], size: Size) -> Result<(), EditError> {
    let around = Rect::of(plugs.iter().flat_map(|f| f.pads.iter().map(|p| p.position)));
    let found = ecad_outline::find(other);
    let is_same = found.as_ref().is_some_and(|f| match size {
        Size::Same => true,
        Size::Around => false,
        Size::Fitting => {
            let ([w, h], [pw, ph]) = ([f.bounds.size()].map(|s| [s.0, s.1])[0], [around.size()].map(|s| [s.0, s.1])[0]);
            pw.max(ph) as f64 > MOST * w.max(h) as f64
        }
    });
    let edge: Vec<String> = match &found {
        Some(f) if is_same => f.edge.iter().filter_map(|n| copied(&other.doc, *n)).collect(),
        _ => {
            let (a, b) = (around.min - pt(MARGIN, MARGIN), around.max + pt(MARGIN, MARGIN));
            Edge::straight(&[a, pt(b.x, a.y), b, pt(a.x, b.y)]).items()
        }
    };
    let area = ecad_shape::closed::board_area(other, 5_000).area;
    let ring = area.polygons.iter().map(|p| p.outline.clone()).max_by(|a, b| ecad_poly::ring_area(a).abs().total_cmp(&ecad_poly::ring_area(b).abs()));
    let ends = Rect { min: around.min - pt(MARGIN, MARGIN), max: around.max + pt(MARGIN, MARGIN) };
    let is_on = |p: Pt| if is_same { ring.as_ref().is_some_and(|r| ring_contains(r, p)) } else { ends.min.x < p.x && p.x < ends.max.x && ends.min.y < p.y && p.y < ends.max.y };
    let roles = Roles::of(other);
    let holes: Vec<(Pt, Nm)> = other
        .footprints
        .iter()
        .zip(&roles.parts)
        .filter(|(_, r)| r.kind == Kind::MountingHole)
        .filter_map(|(f, _)| {
            let pad = f.pads.iter().filter(|p| p.drill.is_some()).max_by_key(|p| p.drill.map(|d| d.size.x))?;
            Some((pad.position, pad.drill?.size.x))
        })
        .filter(|(at, _)| is_on(*at))
        .collect();
    out.board.edit("Edge", |e| {
        for item in &edge {
            let node = e.add(item)?;
            e.set_layer(node, Layer::EDGE)?;
        }
        for (i, (at, wide)) in holes.iter().enumerate() {
            e.add(&hole(i + 1, *at, *wide))?;
        }
        Ok::<_, EditError>(())
    })?;
    if let (true, Some(ring)) = (is_same, &ring) {
        out.edge_gap = narrow(&out.board, ring);
    }
    let screws = match holes.len() {
        0 => String::new(),
        1 => ", with its screw hole".to_owned(),
        n => format!(", with its {n} screw holes"),
    };
    out.notes.push(if is_same { format!("Its edge is that of {name}{screws}") } else { "Its edge goes around the plugs. Make it as large as you need".to_owned() });
    Ok(())
}

/// How near the plugs come to the edge, if that is nearer than a new project allows.
fn narrow(board: &Board, ring: &[Pt]) -> Option<f64> {
    let mm = |p: Pt| [f64::from(p.x) / f64::from(MM), f64::from(p.y) / f64::from(MM)];
    let away = |p: [f64; 2], i: usize| {
        let (a, b) = (mm(ring[i]), mm(ring[(i + 1) % ring.len()]));
        let d = [b[0] - a[0], b[1] - a[1]];
        let t = ((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / (d[0] * d[0] + d[1] * d[1]).max(1e-9);
        let t = t.clamp(0.0, 1.0);
        (p[0] - a[0] - t * d[0]).hypot(p[1] - a[1] - t * d[1])
    };
    let pads = board.footprints.iter().flat_map(|f| &f.pads).filter(|p| p.kind != PadKind::Mechanical);
    let gaps = pads.map(|p| {
        let size = mm(p.stack.on(Layer::F_CU).size);
        (0..ring.len()).map(|i| away(mm(p.position), i)).fold(f64::INFINITY, f64::min) - size[0].max(size[1]) / 2.0
    });
    let least = gaps.fold(f64::INFINITY, f64::min);
    // The edge is drawn with corners where it is round.
    (0.05..Limit::Edge.usual()).contains(&least).then(|| ((least - 0.005) * 100.0).floor() / 100.0)
}

fn hole(number: usize, at: Pt, wide: Nm) -> String {
    let d = format_mm(wide);
    let around = format_mm(wide / 2 + MM / 4);
    format!(
        "(footprint \"MountingHole_{d}mm\" (layer \"F.Cu\") (at {} {}) (attr board_only exclude_from_pos_files exclude_from_bom) \
         (property \"Reference\" \"H{number}\" (at 0 0 0) (layer \"F.Fab\") (hide yes) (effects (font (size 1 1) (thickness 0.15)))) \
         (property \"Value\" \"Screw\" (at 0 0 0) (layer \"F.Fab\") (hide yes) (effects (font (size 1 1) (thickness 0.15)))) \
         (fp_circle (center 0 0) (end {around} 0) (stroke (width 0.05) (type solid)) (fill no) (layer \"F.CrtYd\")) \
         (fp_circle (center 0 0) (end {around} 0) (stroke (width 0.05) (type solid)) (fill no) (layer \"B.CrtYd\")) \
         (pad \"\" np_thru_hole circle (at 0 0) (size {d} {d}) (drill {d}) (layers \"*.Cu\" \"*.Mask\")))",
        format_mm(at.x),
        format_mm(at.y)
    )
}

/// A drawing as text without its identity. `None` if it is a part of a footprint.
fn copied(doc: &Doc, node: NodeId) -> Option<String> {
    if !doc.head(node)?.starts_with("gr_") {
        return None;
    }
    let mut out = String::new();
    write(doc, node, &mut out);
    Some(out)
}

fn write(doc: &Doc, node: NodeId, out: &mut String) {
    match doc.kind(node) {
        Token::List => {
            out.push('(');
            for c in doc.children(node) {
                if !matches!(doc.head(c), Some("uuid" | "tstamp" | "locked" | "group")) {
                    write(doc, c, out);
                    out.push(' ');
                }
            }
            out.push(')');
        }
        Token::Str => {
            out.push('"');
            out.push_str(doc.raw(node));
            out.push('"');
        }
        _ => out.push_str(doc.raw(node)),
    }
}
