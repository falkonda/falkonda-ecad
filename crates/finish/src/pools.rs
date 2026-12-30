//! Copper areas on the outer layers for supplies with much current, around the pads and tracks that they have there.
//! The tracks are laid already and stay: an area only takes what room is left, as engineers draw it.

use crate::doubts::CURVES;
use crate::fine::via_width;
use crate::ground::zone;
use crate::share::thin;
use crate::spokes::{mend, open, starved};
use ecad_autoroute::SUPPLY_AREA;
use ecad_board::{Board, EditError, Layer, NetId};
use ecad_geom::{MM, Nm, Pt};
use ecad_intent::Intent;
use ecad_poly::{Corners, Fit, PolySet, Segment};
use ecad_roles::{NetKind, Roles};
use ecad_rules::Rules;
use ecad_shape::polygon::Curves;
use std::collections::HashSet;

/// Current that asks for an area whatever the net is for, in amperes.
const MUCH: f64 = 1.0;
/// A supply that is known to carry less is well served by its track. Mostly nobody knows it, and people give an area to
/// those as well.
const LITTLE: f64 = 0.3;
/// More than what is safe to touch has gaps that an area should not get near to.
const SAFE_VOLTS: f64 = 60.0;
/// Pads and tracks up to twice as far from each other get one area.
const REACH: Nm = 2 * MM;
/// So far the area goes beyond them: a pad at its edge needs copper on the far side of its gap, for its spokes to end on.
const BEYOND: Nm = MM;
/// An area has to have so much more copper than what it is around.
const WORTH: f64 = 1.5;
/// So far areas keep from fast tracks on the other side of a board with two layers, whose current comes back below them.
const FAST: Nm = MM;

/// An area so close to a pad takes its spokes.
const NEAR: Nm = MM;

struct Pool {
    layer: Layer,
    net: NetId,
    area: PolySet,
}

/// Lays such areas where all stays connected with them, and gives the names of their supplies. With `nets`, only for
/// those. The areas of the board have to be filled, and are again after it if there are new ones. Pads with too few
/// spokes are mended then too.
pub fn add_supply_areas(board: &mut Board, rules: &Rules, nets: Option<&HashSet<NetId>>) -> Result<Vec<String>, EditError> {
    let roles = Roles::of(board);
    let mut pools = pools(board, &Intent::of(board, &roles, rules));
    pools.retain(|p| nets.is_none_or(|n| n.contains(&p.net)));
    if pools.is_empty() {
        return Ok(Vec::new());
    }
    let wide = thin(board, &roles, via_width(board));
    let (was_open, was_starved) = (open(board), starved(board));
    let mut chosen: Vec<&Pool> = pools.iter().collect();
    let mut new = with(board, &chosen, wide)?;
    if open(&new) > was_open {
        // Some of them cut something off.
        chosen.clear();
        for pool in &pools {
            chosen.push(pool);
            let tried = with(board, &chosen, wide)?;
            if open(&tried) > was_open {
                chosen.pop();
            }
        }
        new = with(board, &chosen, wide)?;
    }
    mend(&mut new)?;
    // Others leave a pad beside them with too few spokes.
    let cold: Vec<Pt> = {
        let nodes = starved(&new);
        let pads = new.footprints.iter().flat_map(|f| &f.pads);
        pads.filter(|p| nodes.contains(&p.node) && !was_starved.contains(&p.node)).map(|p| p.position).collect()
    };
    if !cold.is_empty() {
        chosen.retain(|pool| !cold.iter().any(|&at| is_near(&pool.area, at)));
        new = with(board, &chosen, wide)?;
        mend(&mut new)?;
    }
    if chosen.is_empty() {
        return Ok(Vec::new());
    }
    *board = new;
    let mut names: Vec<String> = chosen.iter().map(|p| board.nets[p.net.0 as usize].rsplit('/').next().unwrap_or("").to_owned()).collect();
    names.dedup();
    Ok(names)
}

/// Says why there are such areas.
pub fn told_supply_areas(names: &[String]) -> Option<String> {
    let has = if names.len() > 1 { "have" } else { "has" };
    (!names.is_empty()).then(|| format!("{} {has} areas of copper on the outer layers, which carry more current and stay cooler than tracks", names.join(", ")))
}

/// The board with these areas. Where two overlap, the smaller one goes first.
fn with(board: &Board, pools: &[&Pool], wide: f64) -> Result<Board, EditError> {
    let mut new = board.clone();
    let names = board.nets.clone();
    new.edit("Areas for supplies", |e| {
        let mut pools = pools.to_vec();
        pools.sort_by(|a, b| b.area.area().total_cmp(&a.area.area()));
        for (i, p) in pools.iter().enumerate() {
            let over = board.zones.iter().filter(|z| z.keepout.is_none() && z.layers.contains(p.layer)).map(|z| z.priority).max();
            for part in &p.area.polygons {
                let text = zone(p.layer, &part.outline, over.map_or(0, |o| o + 1) + i as u32, wide);
                let node = e.add(&text.replacen("(hatch", &format!("(name \"{SUPPLY_AREA}\") (hatch"), 1))?;
                e.set_net(node, &names[p.net.0 as usize])?;
            }
        }
        Ok::<_, EditError>(())
    })?;
    let poured = ecad_fill::refill(new.clone());
    new.edit("Fill zones", |e| poured.store(e))?;
    Ok(new)
}

fn pools(board: &Board, intent: &Intent) -> Vec<Pool> {
    let curves = Curves { max_error: CURVES, fit: Fit::Outside };
    let mut out = Vec::new();
    for net in (1..board.nets.len() as u32).map(NetId) {
        let what = intent.net(net);
        let amps = what.amps.iter().map(|a| a.amps).chain(what.feeds.iter().map(|f| f.amps)).reduce(f64::max);
        let gets_one = match what.kind {
            NetKind::Ground => false,
            NetKind::Supply => amps.is_none_or(|a| a >= LITTLE),
            _ => amps.is_some_and(|a| a >= MUCH),
        };
        if !gets_one || what.volts.is_some_and(|v| v.abs() > SAFE_VOLTS) {
            continue;
        }
        for layer in [Layer::F_CU, Layer::B_CU] {
            let has_one = board.zones.iter().any(|z| z.keepout.is_none() && z.net == net && z.layers.contains(layer));
            if has_one {
                continue;
            }
            let pads = board.footprints.iter().flat_map(|f| &f.pads).filter(|p| p.net == net && p.layers.contains(layer));
            let pads: Vec<PolySet> = pads.map(|p| curves.pad(p, p.stack.on(layer), 0)).collect();
            let tracks = board.tracks.iter().filter(|t| t.net == net && t.layer == layer);
            let mut copper = PolySet::new();
            pads.iter().cloned().chain(tracks.map(|t| curves.track(t.start, t.end, t.width))).for_each(|p| copper.append(p));
            copper.simplify();
            // What lies close together grows into one.
            let mut area = copper.clone();
            area.inflate(REACH, Corners::ChamferAll, CURVES);
            area.inflate(BEYOND - REACH, Corners::ChamferAll, CURVES);
            keep_from_fast(board, intent, layer, &mut area);
            area.polygons.retain(|part| {
                let part = PolySet { polygons: vec![part.clone()] };
                let mut own = copper.clone();
                own.intersect(&part);
                let has = |p: &&PolySet| p.polygons.iter().any(|p| part.contains(p.outline[0]));
                pads.iter().filter(has).count() > 1 && part.area() > WORTH * own.area()
            });
            area.polygons.iter_mut().for_each(|p| p.holes.clear());
            if !area.is_empty() {
                out.push(Pool { layer, net, area });
            }
        }
    }
    out
}

fn keep_from_fast(board: &Board, intent: &Intent, layer: Layer, area: &mut PolySet) {
    if board.layers.iter().filter(|l| l.layer.is_copper()).count() > 2 {
        return;
    }
    let curves = Curves { max_error: CURVES, fit: Fit::Outside };
    let mut fast = PolySet::new();
    for t in board.tracks.iter().filter(|t| t.layer != layer && intent.net(t.net).bus.is_fast()) {
        fast.append(curves.track(t.start, t.end, t.width + 2 * FAST));
    }
    if !fast.is_empty() {
        fast.simplify();
        area.subtract(&fast);
    }
}

fn is_near(area: &PolySet, at: Pt) -> bool {
    area.contains(at) || area.distance_sq(&Segment { a: at, b: at }) < i64::from(NEAR).pow(2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ecad_shape::Places;

    /// Three capacitors at a supply, joined by a track, and a signal across the board.
    fn supplied(net: &str, across: &str) -> Board {
        let part = |i: usize, x: f64| format!(
            r#"(footprint "X:C" (layer "F.Cu") (at {x} 10) (property "Reference" "C{i}" (at 0 0) (layer "F.SilkS"))
               (pad "1" smd rect (at 0 -1) (size 1 1) (layers "F.Cu") (net "{net}"))
               (pad "2" smd rect (at 0 1) (size 1 1) (layers "F.Cu") (net "GND")))"#
        );
        let parts: String = [8.0, 11.0, 14.0].iter().enumerate().map(|(i, &x)| part(i + 1, x)).collect();
        let mut board = Board::parse(format!(
            r#"(kicad_pcb (version 20260206) (generator "x") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
               (gr_rect (start 0 0) (end 30 20) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts"))
               {parts} (segment (start 8 9) (end 14 9) (width 0.3) (layer "F.Cu") (net "{net}")) {across}
               (zone (net "GND") (layer "F.Cu") (hatch edge 0.5) (connect_pads (clearance 0.2)) (min_thickness 0.2)
               (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts (xy 0 0) (xy 30 0) (xy 30 20) (xy 0 20)))))"#
        )).unwrap();
        let poured = ecad_fill::refill(board.clone());
        board.edit("Fill zones", |e| poured.store(e)).unwrap();
        board
    }

    fn areas(board: &mut Board) -> usize {
        let rules = Rules::load(board, &Places::new(board));
        add_supply_areas(board, &rules, None).unwrap().len()
    }

    #[test]
    fn a_supply_gets_an_area_around_its_pads() {
        let mut board = supplied("+5V", "");
        let (zones, was_open) = (board.zones.len(), open(&board));
        assert_eq!(areas(&mut board), 1);
        assert_eq!(board.zones.len(), zones + 1);
        assert_eq!(&*board.nets[board.zones[zones].net.0 as usize], "+5V");
        assert!(board.zones[zones].priority > board.zones[0].priority);
        assert!(open(&board) <= was_open && starved(&board).is_empty());
        assert_eq!(told_supply_areas(&["+5V".into()]).unwrap().split(" has").next(), Some("+5V"));
        // It is there now.
        assert_eq!(areas(&mut board), 0);
        // It goes with the tracks.
        ecad_autoroute::strip(&mut board).unwrap();
        assert_eq!(board.zones.len(), zones);
    }

    #[test]
    fn signals_and_dangerous_supplies_get_none() {
        for net in ["SDA", "+400V"] {
            assert_eq!(areas(&mut supplied(net, "")), 0, "{net}");
        }
    }

    #[test]
    fn a_fast_pair_keeps_its_ground_on_the_other_side() {
        let pair = r#"(segment (start 0.5 9) (end 29 9) (width 0.2) (layer "B.Cu") (net "HDMI_D2_P"))
                      (segment (start 0.5 9.4) (end 29 9.4) (width 0.2) (layer "B.Cu") (net "HDMI_D2_N"))"#;
        let ends: String = [("J1", 0.5), ("J2", 29.0)].iter().map(|(name, x)| format!(
            r#"(footprint "X:J" (layer "B.Cu") (at {x} 9.2) (property "Reference" "{name}" (at 0 0) (layer "B.SilkS"))
               (pad "1" smd rect (at 0 -0.2) (size 0.2 0.2) (layers "B.Cu") (net "HDMI_D2_P"))
               (pad "2" smd rect (at 0 0.2) (size 0.2 0.2) (layers "B.Cu") (net "HDMI_D2_N")))"#
        )).collect();
        let mut board = supplied("+5V", &(ends + pair));
        let zones = board.zones.len();
        areas(&mut board);
        let above = |p: Pt| board.zones[zones..].iter().any(|z| z.outline.iter().any(|ring| ecad_poly::ring_contains(ring.points(), p)));
        assert!(!above(Pt { x: 125 * MM / 10, y: 92 * MM / 10 }));
    }
}
