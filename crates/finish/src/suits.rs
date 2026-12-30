//! Looks at what is on a board, and says which factory can make that, where it can't, and what costs extra.
//! The rules of the board don't count here: they may allow what nobody used, and forbid what every factory makes.

use crate::doubts::{CURVES, count};
use crate::factories::{Can, FACTORIES, Factory, Film, Sort, is_less, short};
use crate::making::{SPECIAL, extra_for_back};
use crate::sizes::{Limit, Sizes};
use ecad_board::{Beside, Board, Layer, PadKind};
use ecad_drc::{Decisions, Kind};
use ecad_flex::{Flex, Material, Stiffener};
use ecad_geom::{MM, Nm};
use ecad_sexpr::NodeId;
use ecad_shape::closed::board_area;
use ecad_stackup::Pressing;

/// Something that a factory can't make, or wants more money for.
#[derive(Clone, PartialEq, Debug)]
pub struct Point {
    /// What it is, and what would be right.
    pub text: String,
    /// Where it is. Empty if it is about the whole board.
    pub nodes: Vec<NodeId>,
}

/// How a board suits a factory.
#[derive(Clone, Debug)]
pub struct Suits {
    pub factory: Factory,
    /// It says nothing about boards with so many layers, or with film.
    pub is_unknown: bool,
    /// What is outside of its limits. Some make it all the same if one asks.
    pub no: Vec<Point>,
    /// What it can make, for more money.
    pub dearer: Vec<Point>,
}

impl Suits {
    /// Whether all of the board is within its limits.
    pub fn can(&self) -> bool {
        !self.is_unknown && self.no.is_empty()
    }

    /// In a few words.
    pub fn word(&self) -> &'static str {
        match () {
            () if self.is_unknown => "not known",
            () if !self.no.is_empty() => "outside its limits",
            () if !self.dearer.is_empty() => "costs more",
            () => "can make it",
        }
    }
}

/// A size in millimetres and what has it.
type Found = (f64, Vec<NodeId>);

/// What is on a board, smallest things only as far as some factory minds them.
struct Measured {
    sort: Sort,
    flex: Flex,
    size: [f64; 2],
    tracks: Vec<Found>,
    holes: Vec<Found>,
    /// Vias with their holes.
    vias: Vec<(f64, Found)>,
    gaps: Vec<Found>,
    rings: Vec<Found>,
    edge: Vec<Found>,
    between_holes: Vec<Found>,
    hole_to_copper: Vec<Found>,
    short_vias: Vec<NodeId>,
    presses: usize,
    /// Parts that are soldered on the front and on the back.
    sides: [Vec<NodeId>; 2],
}

fn mm(v: Nm) -> f64 {
    f64::from(v) / f64::from(MM)
}

impl Measured {
    fn new(board: &Board) -> Result<Measured, String> {
        let flex = Flex::of(board);
        let sort = Sort::with(board, &flex);
        // The widest limit of all, so that one look is enough for every factory.
        let widest = |of: &dyn Fn(&Can) -> f64| {
            FACTORIES.iter().filter_map(|f| (f.can)(sort)).map(|c| of(&c)).fold(0.0, f64::max)
        };
        let limits = [
            (Limit::Gap, widest(&|c| c.gap.max(c.cheap.gap))),
            (Limit::Ring, widest(&|c| c.ring.max(c.cheap.ring))),
            (Limit::Edge, widest(&|c| c.edge)),
            (Limit::BetweenHoles, widest(&|c| c.between_holes)),
            (Limit::HoleToCopper, widest(&|c| c.hole_to_copper.unwrap_or(0.0))),
        ];
        let kinds =
            [Kind::Clearance, Kind::AnnularWidth, Kind::CopperEdgeClearance, Kind::HoleToHole, Kind::HoleClearance];
        let sizes = Sizes::of(board)?.only(&limits, &kinds);
        let mut looked_at = board.clone();
        looked_at.beside = Beside { rules: Some("".into()), ..Beside::default() };
        sizes.set_aside(&mut looked_at);
        let checked = ecad_drc::check_with(looked_at, None, &Decisions::default(), false);
        let of = |kind: Kind| {
            let all = checked.findings.iter().filter(|f| f.kind == kind);
            all.filter_map(|f| Some((mm(f.actual?), f.items.iter().map(|i| i.node).collect()))).collect::<Vec<Found>>()
        };

        let drilled = board.footprints.iter().flat_map(|f| &f.pads).filter_map(|p| {
            let size = p.drill.as_ref()?.size;
            Some((mm(size.x.min(size.y)), vec![p.node]))
        });
        let vias = board.vias.iter().filter(|v| v.kind != ecad_board::ViaKind::Micro);
        let vias: Vec<_> = vias.map(|v| (mm(v.size_on(v.top)), (mm(v.drill), vec![v.node]))).collect();
        let area = board_area(board, CURVES).area;
        let (w, h) = area.bounds().size();
        let size = if area.is_empty() { [0, 0] } else { [i64::from(w), i64::from(h)] };
        let pressing = Pressing::of(board);
        let sides = [Layer::F_CU, Layer::B_CU].map(|side| {
            let soldered = |f: &&ecad_board::Footprint| {
                f.side == side && !f.has_attribute("dnp") && f.pads.iter().any(|p| p.kind == PadKind::Smd)
            };
            board.footprints.iter().filter(soldered).map(|f| f.node).collect()
        });
        Ok(Measured {
            sort,
            flex,
            size: size.map(|v| (v as f64 / f64::from(MM) * 100.0).round() / 100.0),
            tracks: board.tracks.iter().map(|t| (mm(t.width), vec![t.node])).collect(),
            holes: drilled.filter(|h| h.0 > 0.0).chain(vias.iter().map(|v| v.1.clone())).collect(),
            vias,
            gaps: of(Kind::Clearance),
            rings: of(Kind::AnnularWidth),
            edge: of(Kind::CopperEdgeClearance),
            between_holes: of(Kind::HoleToHole),
            hole_to_copper: of(Kind::HoleClearance),
            short_vias: pressing.holes.iter().flat_map(|h| &h.vias).map(|v| v.0).collect(),
            presses: pressing.presses,
            sides,
        })
    }
}

/// All of these that are smaller than `least`, in one sentence. `one` and `many` say it with the size in place
/// of `{}`, which reads "0.1 mm" or "down to 0.1 mm".
fn under(found: &[Found], least: f64, one: &str, many: &str, right: &str) -> Option<Point> {
    let mut small: Vec<&Found> = found.iter().filter(|f| is_less(f.0, least)).collect();
    // The smallest comes first, so that this is what one sees.
    small.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (first, last) = (small.first()?.0, small.last()?.0);
    let down = if last - first < 1e-3 { "" } else { "down to " };
    let size = format!("{down}{} mm", short((first * 1e3).round() / 1e3));
    let mut nodes: Vec<NodeId> = Vec::new();
    for n in small.iter().flat_map(|f| &f.1) {
        if !nodes.contains(n) && nodes.len() < MOST {
            nodes.push(*n);
        }
    }
    let what = if small.len() == 1 { one } else { many }.replace("{}", &size);
    let text = format!("{} {what}. {right} {} mm", small.len(), short(least));
    Some(Point { text, nodes })
}

/// More places than this at once show nothing any more.
const MOST: usize = 200;

/// How each factory that we know suits a board, looking at its copper and holes and not at its rules. Fails with
/// words if the board keeps its rules where they can't be read.
pub fn suits(board: &Board) -> Result<Vec<Suits>, String> {
    let m = Measured::new(board)?;
    Ok(FACTORIES.iter().map(|f| judge(*f, &m)).collect())
}

/// Whether it has plates that thick, from the same pages as its other limits for film.
fn stiffener(factory: &Factory, s: &Stiffener) -> Option<Point> {
    let point = |text: String| Some(Point { text, nodes: vec![s.node] });
    let has: &[f64] = match (factory.name, s.material) {
        ("OSH Park", _) => return point(format!("{} can't be had. It glues on no plates", s.name())),
        ("JLCPCB", Material::Polyimide) => &[0.1, 0.15, 0.2, 0.225, 0.25],
        ("JLCPCB", Material::Fr4) => &[0.1, 0.2, 0.4, 0.6, 0.8, 1.0, 1.2, 1.6],
        ("JLCPCB", Material::Steel) => &[0.1, 0.2, 0.3],
        ("JLCPCB", Material::Aluminium) => return point(format!("{} is of aluminium. It has polyimide, FR4 and steel", s.name())),
        _ => return None,
    };
    let is = mm(s.thickness);
    if has.iter().any(|h| (h - is).abs() < 1e-3) {
        return None;
    }
    let all: Vec<String> = has.iter().map(f64::to_string).collect();
    point(format!("{} is {} mm thick. Of {} it has {} mm", s.name(), short(is), s.material.in_words(), all.join(", ")))
}

fn judge(factory: Factory, m: &Measured) -> Suits {
    let whole = |text: String| Point { text, nodes: Vec::new() };
    if let Some(why) = (factory.refuses)(m.sort) {
        return Suits { factory, is_unknown: false, no: vec![whole(why.to_owned())], dearer: Vec::new() };
    }
    let Some(can) = (factory.can)(m.sort) else {
        return Suits { factory, is_unknown: true, no: Vec::new(), dearer: Vec::new() };
    };
    let needs = "Its limit is";
    let tracks = ("track of {}", "tracks of {}");
    let gaps = ("gap of {} between copper", "gaps of {} between copper");
    let holes = ("hole of {}", "holes of {}");
    let rings = ("hole with only {} of copper around it", "holes with only {} of copper around them");
    let to_copper = can.hole_to_copper.unwrap_or(0.0);
    let mut no: Vec<Point> = [
        under(&m.tracks, can.track, tracks.0, tracks.1, needs),
        under(&m.gaps, can.gap, gaps.0, gaps.1, needs),
        under(&m.holes, can.hole, holes.0, holes.1, needs),
        under(&m.rings, can.ring, rings.0, rings.1, needs),
        under(&m.edge, can.edge, "piece of copper {} from the edge", "pieces of copper {} from the edge", needs),
        under(&m.between_holes, can.between_holes, "gap of {} between holes", "gaps of {} between holes", needs),
        under(&m.hole_to_copper, to_copper, "gap of {} between a hole and copper", "gaps of {} between holes and copper", needs),
    ]
    .into_iter()
    .flatten()
    .collect();
    let [a, b] = [m.size[0].max(m.size[1]), m.size[0].min(m.size[1])];
    if let Some([long, wide]) = (factory.largest)(m.sort)
        && (a > long || b > wide)
    {
        no.push(whole(format!("The board is {a} × {b} mm. The largest is {long} × {wide} mm")));
    }
    no.extend(m.flex.stiffeners.iter().filter_map(|s| stiffener(&factory, s)));
    let short_vias = |text: String| Point { text, nodes: m.short_vias.clone() };
    let mut dearer = Vec::new();
    if !m.short_vias.is_empty() {
        let n = count(m.short_vias.len(), "via ends", "vias end");
        match factory.short_vias {
            Some(false) => no.push(short_vias(format!("{n} inside the board. It makes only vias that go through"))),
            Some(true) => {
                let presses = if m.presses > 1 { format!(", so it is pressed {} times", m.presses) } else { String::new() };
                dearer.push(short_vias(format!("{n} inside the board{presses}. Vias that go through cost nothing extra")));
            }
            None => dearer.push(short_vias(format!("{n} inside the board. Its page doesn't say whether it makes them"))),
        }
    }

    // What it can't make at all is not told twice.
    let above = |found: &[Found], least: f64| -> Vec<Found> {
        found.iter().filter(|f| !is_less(f.0, least)).cloned().collect()
    };
    let cheap = can.cheap;
    let free = "It costs nothing extra from";
    let more = [
        under(&above(&m.tracks, can.track), cheap.track, tracks.0, tracks.1, free),
        under(&above(&m.gaps, can.gap), cheap.gap, gaps.0, gaps.1, free),
        under(&above(&m.holes, can.hole), cheap.hole, holes.0, holes.1, free),
        under(&above(&m.rings, can.ring), cheap.ring, rings.0, rings.1, free),
    ];
    dearer.extend(more.into_iter().flatten());
    if let Some((hole, via)) = cheap.small {
        let small: Vec<_> = m.vias.iter().filter(|(v, h)| !is_less(h.0, cheap.hole) && is_less(h.0, hole) && is_less(*v, via)).collect();
        if !small.is_empty() {
            let n = count(small.len(), "via is", "vias are");
            let text = format!("{n} narrower than {via} mm with a hole under {hole} mm. A via of {via} mm or a hole of {hole} mm costs nothing extra");
            dearer.push(Point { text, nodes: small.iter().flat_map(|v| v.1.1.iter().copied()).take(MOST).collect() });
        }
    }
    if m.sides.iter().all(|s| !s.is_empty()) {
        // The fewer of the two are the ones to move.
        let (few, at) = if m.sides[0].len() < m.sides[1].len() { (&m.sides[0], "front") } else { (&m.sides[1], "back") };
        let n = count(few.len(), "part is", "parts are");
        let price = if factory.name == "JLCPCB" { format!("about {:.0} dollars", extra_for_back()) } else { "extra".to_owned() };
        let text = format!("{n} soldered on the {at}, the rest on the other side. If the factory puts the parts on, the second side costs {price}");
        dearer.push(Point { text, nodes: few.clone() });
    }
    if factory.name == "PCBWay" && m.sort.film == Film::Some {
        dearer.push(whole("It tells the price of a board with flexible parts only when asked, in 1 or 2 days".to_owned()));
    }
    if factory.name == "JLCPCB" && m.sort.film == Film::None && m.sort.layers <= 4 && a > SPECIAL {
        dearer.push(whole(format!("The board is {a} mm long. Up to about {SPECIAL:.0} mm there is a special price")));
    }
    Suits { factory, is_unknown: false, no, dearer }
}
