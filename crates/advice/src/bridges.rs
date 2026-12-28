//! Pads that carry heat or a large current, and hang on thin bridges to the copper around them.

use crate::text::number;
use crate::{Advisor, mm};
use ecad_board::{Board, Layer};
use ecad_geom::{MM, Nm};
use ecad_guide::{Basis, Fix, Level, Mark, Tip};
use ecad_intent::{Reason, Strong, join_well};
use ecad_poly::Fit;
use ecad_roles::PadRef;
use ecad_shape::item::poured;
use ecad_shape::polygon::Curves;
use ecad_shape::Shape;
use ecad_signal::current::Bar;

/// So far outside of a pad it is seen how it is joined.
const AWAY: Nm = 60_000;
/// How often its edge is looked at, in millimetres.
const STEP: f64 = 0.05;
/// A bridge is so short that its heat leaves at both ends. It carries so many times what a long track of its
/// width does.
const SHORT: f64 = 4.0;
/// So much of the edge joined is no bridge.
const WHOLE: f64 = 0.6;

/// How a pad hangs together with what is around it.
struct Hold {
    /// Bridges to areas.
    count: usize,
    /// How wide they and the tracks at the pad are together, in millimetres.
    width: f64,
    is_whole: bool,
}

impl Advisor {
    /// Tips about pads that need more copper than the bridges to an area give them. One for each reason, about the
    /// worst of them, and with all parts that it holds for.
    pub(crate) fn bridges(&self, board: &Board) -> Vec<Tip> {
        let mut found: [Vec<(PadRef, Reason, Hold)>; 3] = Default::default();
        for Strong { pad: r, reason } in self.intent.strong_pads(board, &self.roles) {
            let Some(hold) = self.hold(board, r).filter(|h| h.count > 0 && !h.is_whole) else { continue };
            let is_enough = match reason {
                Reason::Amps(amps) => hold.width * SHORT >= self.width_for(amps),
                // Vias in the pad take its heat to other layers.
                Reason::Heat => ecad_intent::is_told(board, r) || self.has_via(board, r),
                Reason::Power => ecad_intent::is_told(board, r),
            };
            if !is_enough {
                found[match reason { Reason::Amps(_) => 0, Reason::Power => 1, Reason::Heat => 2 }].push((r, reason, hold));
            }
        }
        found.iter().filter(|f| !f.is_empty()).map(|pads| self.bridge_tip(board, pads)).collect()
    }

    fn width_for(&self, amps: f64) -> f64 {
        Bar { width: 1.0, thickness: self.lines.stack.thickness(Layer::F_CU), is_inner: false }.width_for(amps, crate::impedance::WARMING)
    }

    fn has_via(&self, board: &Board, r: PadRef) -> bool {
        let p = &board.footprints[r.part as usize].pads[r.pad as usize];
        let shape = Shape::Group(ecad_shape::item::pad_copper(p, p.stack.on(board.footprints[r.part as usize].side), 5_000));
        board.vias.iter().any(|v| v.net == p.net && shape.contains(v.position))
    }

    /// Goes around a pad and looks where the copper of areas comes to it.
    fn hold(&self, board: &Board, r: PadRef) -> Option<Hold> {
        let p = &board.footprints[r.part as usize].pads[r.pad as usize];
        let mut all = Hold { count: 0, width: 0.0, is_whole: false };
        for &layer in &self.picture.layers {
            if p.drill.is_none() && !p.layers.contains(layer) {
                continue;
            }
            let zones = board.zones.iter().filter(|z| z.net == p.net && z.keepout.is_none() && z.teardrop.is_none() && z.layers.contains(layer));
            let copper: Vec<_> = zones.map(|z| poured(z, layer)).collect();
            let around = Curves { max_error: 5_000, fit: Fit::Outside }.pad(p, p.stack.on(layer), AWAY);
            let ring = &around.polygons.first()?.outline;
            let mut seen: Vec<bool> = Vec::new();
            for (i, &a) in ring.iter().enumerate() {
                let b = ring[(i + 1) % ring.len()];
                let steps = (mm(a, b) / STEP).ceil().max(1.0) as usize;
                let at = |k: usize| crate::sheet::between(a, b, k as f64 / steps as f64);
                seen.extend((0..steps).map(|k| copper.iter().any(|c| c.contains(at(k)))));
            }
            let joined = seen.iter().filter(|s| **s).count();
            all.is_whole |= joined as f64 > WHOLE * seen.len() as f64;
            all.count += (0..seen.len()).filter(|&i| seen[i] && !seen[(i + seen.len() - 1) % seen.len()]).count();
            all.width += joined as f64 * ecad_poly::edges(ring).map(|e| mm(e.a, e.b)).sum::<f64>() / seen.len() as f64;
            let own = self.picture.tracks[p.net.0 as usize].iter().filter(|t| t.layer == layer && around.contains(t.start) != around.contains(t.end));
            // Where areas are, a track to them lies in one of the bridges or beside them.
            all.width += own.map(|t| f64::from(t.width) / f64::from(MM)).sum::<f64>();
        }
        Some(all)
    }

    fn bridge_tip(&self, board: &Board, pads: &[(PadRef, Reason, Hold)]) -> Tip {
        let own = |r: &PadRef| &board.footprints[r.part as usize].pads[r.pad as usize];
        let (worst, reason, hold) = pads.iter().min_by(|a, b| a.2.width.total_cmp(&b.2.width)).expect("one pad at least");
        let mut parts: Vec<u32> = pads.iter().map(|p| p.0.part).collect();
        parts.dedup();
        let name = self.part(worst.part);
        let bridges = if hold.count == 1 { "only one thin bridge".to_owned() } else { format!("only {} thin bridges", hold.count) };
        let bridges = format!("{bridges} with {} mm of copper in all", number(hold.width, 1));
        let says = match reason {
            Reason::Amps(amps) => {
                let width = self.width_for(*amps) / SHORT;
                format!("Up to {} A flow through a pad of {name}, over {bridges}. That needs {} mm.", number(*amps, 1), number(width, 1))
            }
            Reason::Power => format!("The whole current of {name} flows through a pad that {bridges} join{} to the area around.", if hold.count == 1 { "s" } else { "" }),
            Reason::Heat => format!("{name} gets rid of its heat through a pad that {bridges} join{} to the area around.", if hold.count == 1 { "s" } else { "" }),
        };
        let has_holes = pads.iter().any(|p| own(&p.0).drill.is_some());
        let says = says + if has_holes { " Wide bridges at holes and full joints elsewhere help." } else { " Join it over its whole edge. An oven solders it as well." };
        let chosen: Vec<_> = pads.iter().map(|p| own(&p.0).clone()).collect();
        let marks = chosen.iter().map(|p| Mark::point(p.position)).collect();
        let nodes: Vec<_> = chosen.iter().map(|p| p.node).collect();
        let label = if has_holes { "Join them well" } else { "Join them over their whole edge" };
        let fix = Fix::board(label, move |e: &mut ecad_board::Edit| chosen.iter().try_for_each(|p| join_well(e, p)));
        let basis = if matches!(reason, Reason::Amps(_)) { Basis::Calculated } else { Basis::RuleOfThumb };
        let title = match &parts[..] {
            [_] => format!("{name} hangs on thin bridges of copper"),
            [a, b] => format!("{} and {} hang on thin bridges of copper", self.part(*a), self.part(*b)),
            _ => format!("{name} and {} other parts hang on thin bridges of copper", parts.len() - 1),
        };
        let tip = Tip::new("thin-bridges", Level::Advice, title);
        let lesson = if matches!(reason, Reason::Heat) { "heat" } else { "current" };
        Tip { fix: Some(fix), ..tip.says(says).basis(basis).lesson(lesson).about(nodes).marks(marks) }
    }
}
