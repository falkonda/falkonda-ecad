//! Where the copies lie, and what holds them together.

use crate::piece::{Piece, Side};
use crate::{Cut, MOST, Wish, short};
use ecad_geom::{MM, Nm, Pt, Rect, pt};
use ecad_poly::{PolySet, Ring};

/// Between boards with bridges, wide enough for the mill.
const GAP: Nm = 2 * MM;
/// Between a part that stands out over the edge and the next board.
const FROM_PART: Nm = MM;
const RAIL: Nm = 5 * MM;
/// Bridges: how wide, and how far in an edge may begin where one ends.
const TAB: Nm = 5 * MM;
const DEEPEST: Nm = 5 * MM;
/// There is a bridge about every so many millimetres.
const EVERY: Nm = 55 * MM;
/// The holes along which a bridge breaks, five of them.
pub(crate) const HOLE: Nm = MM * 6 / 10;
const PITCH: Nm = MM;
/// Copper this close to a groove would be torn.
const FROM_SCORE: Nm = MM * 4 / 10;
/// And this close to a milled edge.
const FROM_MILL: Nm = MM / 5;
/// Thinner boards can't have grooves.
const THIN: Nm = MM * 6 / 10;
/// The smallest and largest sheet with grooves.
const SCORED: [Nm; 2] = [70 * MM, 475 * MM];
/// Sheets up to this size are the usual small ones, and up to the second, machines place parts on them everywhere.
const SMALL: Nm = 100 * MM;
const LARGE: Nm = 250 * MM;
const MANY: i64 = 50;
/// Boards smaller than this cost extra to groove.
const NARROW: Nm = 15 * MM;
/// Marks for the machine and holes to hold the sheet: along the strip, and from its outer edge.
const MARK: [Nm; 2] = [10 * MM, 3_850_000];
const PIN: [Nm; 2] = [4 * MM, 2_500_000];

/// A bridge between two boards, or between a board and a strip at the edge.
#[derive(Clone, PartialEq, Debug)]
pub struct Tab {
    pub from: Pt,
    pub to: Pt,
    pub holes: Vec<Pt>,
}

/// Where everything is, in the coordinates of the board that is copied. The first copy lies where that board is.
#[derive(Clone, PartialEq, Debug)]
pub struct Plan {
    pub across: usize,
    pub down: usize,
    pub cut: Cut,
    pub has_rails: bool,
    pub bounds: Rect,
    /// The whole sheet, without what is milled away.
    pub sheet: PolySet,
    /// How far each copy is moved, row by row.
    pub shifts: Vec<Pt>,
    /// The grooves, each from edge to edge.
    pub scores: Vec<[Pt; 2]>,
    pub tabs: Vec<Tab>,
    /// Marks for the machine.
    pub marks: Vec<Pt>,
    /// Holes to hold the sheet.
    pub pins: Vec<Pt>,
}

impl Plan {
    pub fn size(&self) -> Pt {
        self.bounds.max - self.bounds.min
    }

    pub fn count(&self) -> usize {
        self.across * self.down
    }
}

/// The room between copies, and around all of them up to the strips, before one knows how many there are.
#[derive(Clone, Copy)]
struct Room {
    cut: Cut,
    rails: bool,
    between: [Nm; 2],
    around: [Nm; 4],
}

impl Room {
    fn new(piece: &Piece, cut: Cut, rails: bool) -> Room {
        if cut == Cut::Score {
            return Room { cut, rails, between: [0; 2], around: [0; 4] };
        }
        let [left, right, top, bottom] = piece.over;
        let gap = |over: Nm| if over > 0 { GAP.max(over + FROM_PART) } else { GAP };
        let around = if rails { [left, right, top, bottom].map(gap) } else { [0; 4] };
        Room { cut, rails, between: [gap(left + right), gap(top + bottom)], around }
    }

    /// The width of the strips to the left, right, top and bottom. A sheet with grooves has them only along its
    /// longer sides, as grooves have to go from edge to edge.
    fn rails(&self, inner: Pt) -> [Nm; 4] {
        match (self.rails, self.cut) {
            (false, _) => [0; 4],
            (true, Cut::Tabs) => [RAIL; 4],
            (true, Cut::Score) if inner.y > inner.x => [RAIL, RAIL, 0, 0],
            (true, Cut::Score) => [0, 0, RAIL, RAIL],
        }
    }

    /// All copies with what is between them.
    fn inner(&self, piece: Pt, [across, down]: [usize; 2]) -> Option<Pt> {
        let along = |one: Nm, gap: Nm, n: usize| {
            let all = i64::from(one) * n as i64 + i64::from(gap) * (n as i64 - 1);
            Nm::try_from(all).ok().filter(|v| *v < 1500 * MM)
        };
        Some(pt(along(piece.x, self.between[0], across)?, along(piece.y, self.between[1], down)?))
    }

    fn size(&self, piece: Pt, count: [usize; 2]) -> Option<Pt> {
        let inner = self.inner(piece, count)?;
        let (r, a) = (self.rails(inner), self.around);
        Some(pt(inner.x + r[0] + r[1] + a[0] + a[1], inner.y + r[2] + r[3] + a[2] + a[3]))
    }
}

/// Why a board can't have grooves, if it can't.
fn no_score(piece: &Piece) -> Option<String> {
    let copper = Side::ALL.map(|s| piece.copper_to(s)).into_iter().min().unwrap_or(0);
    if !piece.is_box() {
        Some("the board is not a plain rectangle".to_owned())
    } else if piece.over.iter().any(|o| *o > 0) {
        Some("a part stands out over the edge".to_owned())
    } else if piece.thickness < THIN {
        Some(format!("a board of {} mm is too thin for grooves", short(piece.thickness)))
    } else if copper < FROM_SCORE {
        Some(format!("copper lies {} mm from the edge, and grooves need {} mm", short(copper), short(FROM_SCORE)))
    } else {
        None
    }
}

/// How many copies there are, for one way to cut.
fn best_count(piece: &Piece, room: Room, wish: &Wish, most: Nm) -> Option<[usize; 2]> {
    let span = |w: Option<usize>| w.map_or(1..=50, |n| n..=n);
    let mut best: Option<([usize; 2], (i64, i64))> = None;
    for across in span(wish.across) {
        for down in span(wish.down) {
            let asked = wish.across.is_some() && wish.down.is_some();
            let Some(size) = room.size(piece.size(), [across, down]) else { continue };
            let (small, large) = (size.x.min(size.y), size.x.max(size.y));
            let is_right = room.cut == Cut::Tabs || (small >= SCORED[0] && large <= SCORED[1]);
            if !asked && (across * down < 2 || large > most || !is_right) || across * down > MOST {
                continue;
            }
            // More than this many are a nuisance to break apart, unless somebody wants them.
            let count = (across * down) as i64;
            if !asked && count > MANY {
                continue;
            }
            // Small sheets are filled. Of the larger ones, the smallest will do.
            let first = if most == SMALL { -count } else { i64::from(size.x) * i64::from(size.y) / 1_000_000 };
            let rank = (first, i64::from(large - small));
            if best.is_none_or(|b| rank < b.1) {
                best = Some(([across, down], rank));
            }
        }
    }
    best.map(|b| b.0)
}

pub(crate) fn plan(piece: &Piece, wish: &Wish) -> Result<(Plan, Vec<String>), String> {
    let asked = wish.across.unwrap_or(1).saturating_mul(wish.down.unwrap_or(1));
    if asked == 0 || asked > MOST {
        return Err(format!("A panel holds 1 to {MOST} boards"));
    }
    let rails = wish.rails.unwrap_or(true);
    let not_scored = no_score(piece);
    let cuts = match wish.cut {
        Some(cut) => vec![cut],
        None if not_scored.is_none() => vec![Cut::Score, Cut::Tabs],
        None => vec![Cut::Tabs],
    };
    let mut found = None;
    for most in [SMALL, LARGE] {
        for &cut in &cuts {
            let room = Room::new(piece, cut, rails);
            found = found.or_else(|| Some((room, best_count(piece, room, wish, most)?)));
        }
    }
    let (room, count) = found
        .or_else(|| {
            // A person who asks for it gets a large one too.
            let count = [wish.across.unwrap_or(1), wish.down.unwrap_or(1)];
            let is_asked = wish.across.is_some() || wish.down.is_some();
            is_asked.then(|| (Room::new(piece, *cuts.last().unwrap_or(&Cut::Tabs), rails), count))
        })
        .ok_or_else(|| {
            format!("Two of these boards are longer than {} mm together. If you want a panel all the same, say how many boards it holds", short(LARGE))
        })?;
    let mut says = Vec::new();
    let plan = lay(piece, room, count, &mut says)?;
    let size = plan.size();
    let boards = if plan.count() == 1 { "1 board".to_owned() } else { format!("{} boards", plan.count()) };
    let mut all = vec![format!("{boards} on one sheet of {} × {} mm", short(size.x), short(size.y))];
    let is_mixed = wish.cut.is_none();
    all.push(match (plan.cut, &not_scored) {
        (Cut::Score, None) => "They break apart along straight grooves (V-cut), as the board is a rectangle and nothing lies close to its edge".to_owned(),
        (Cut::Score, Some(why)) => format!("Careful with the grooves (V-cut): {why}"),
        (Cut::Tabs, Some(why)) if is_mixed => format!("Small bridges with holes hold them, as {why}"),
        (Cut::Tabs, None) if is_mixed => format!(
            "Small bridges with holes hold them, as a sheet with grooves needs {} to {} mm on both sides",
            short(SCORED[0]), short(SCORED[1])
        ),
        (Cut::Tabs, _) => "Small bridges with holes hold them".to_owned(),
    });
    all.append(&mut says);
    if rails {
        all.push(format!("The strips of {} mm at the edges are for the machine that puts the parts on, with three marks and four holes", short(RAIL)));
    }
    let (small, large) = (size.x.min(size.y), size.x.max(size.y));
    if plan.cut == Cut::Score {
        if small < SCORED[0] || large > SCORED[1] {
            all.push(format!("Careful: a sheet with grooves needs {} to {} mm on both sides", short(SCORED[0]), short(SCORED[1])));
        }
        if piece.size().x.min(piece.size().y) < NARROW {
            all.push(format!("Grooves cost extra at JLCPCB for boards narrower than {} mm", short(NARROW)));
        }
        if rails {
            all.push("At JLCPCB, sheets with grooves need the standard assembly, not the economic one".to_owned());
        }
    }
    if large > LARGE {
        all.push(format!("Careful: sheets over {} mm are too large for some machines that put parts on", short(LARGE)));
    }
    all.push("When you order, say that you bring the panel yourself, with one design in it. The number to order is then that of the sheets".to_owned());
    Ok((plan, all))
}

fn rect(a: Pt, b: Pt) -> Ring {
    let r = Rect::of([a, b]);
    vec![r.min, pt(r.max.x, r.min.y), r.max, pt(r.min.x, r.max.y)]
}

fn lay(piece: &Piece, room: Room, [across, down]: [usize; 2], says: &mut Vec<String>) -> Result<Plan, String> {
    let too_large = || "Such a panel is far too large".to_owned();
    let size = piece.size();
    let inner = room.inner(size, [across, down]).ok_or_else(too_large)?;
    let first = piece.bounds.min;
    let step = pt(size.x + room.between[0], size.y + room.between[1]);
    let shifts: Vec<Pt> =
        (0..down as i32).flat_map(|j| (0..across as i32).map(move |i| pt(step.x * i, step.y * j))).collect();
    let (rails, around) = (room.rails(inner), room.around);
    // The hole in the middle of the strips, and the whole.
    let hollow = Rect { min: first - pt(around[0], around[2]), max: first + inner + pt(around[1], around[3]) };
    let bounds = Rect { min: hollow.min - pt(rails[0], rails[2]), max: hollow.max + pt(rails[1], rails[3]) };

    let mut plan = Plan {
        across,
        down,
        cut: room.cut,
        has_rails: room.rails,
        bounds,
        sheet: PolySet::new(),
        shifts,
        scores: Vec::new(),
        tabs: Vec::new(),
        marks: Vec::new(),
        pins: Vec::new(),
    };
    let copies = |plan: &Plan| {
        let mut all = PolySet::new();
        for by in &plan.shifts {
            let mut one = piece.area.clone();
            one.shift(*by);
            all.append(one);
        }
        all
    };
    match room.cut {
        Cut::Score => {
            let mut lines = Vec::new();
            // A line at the outer edge is no line: there the sheet ends.
            let xs = (0..=across as i32).map(|i| first.x + step.x * i).filter(|x| *x > bounds.min.x && *x < bounds.max.x);
            let ys = (0..=down as i32).map(|j| first.y + step.y * j).filter(|y| *y > bounds.min.y && *y < bounds.max.y);
            lines.extend(xs.map(|x| [pt(x, bounds.min.y), pt(x, bounds.max.y)]));
            lines.extend(ys.map(|y| [pt(bounds.min.x, y), pt(bounds.max.x, y)]));
            plan.scores = lines;
            let mut sheet = PolySet::from(rect(bounds.min, bounds.max));
            // What is open in the boards stays open.
            let mut open = PolySet::from(rect(first, first + inner));
            let mut all = copies(&plan);
            all.simplify();
            open.subtract(&all);
            sheet.subtract(&open);
            plan.sheet = sheet;
        }
        Cut::Tabs => {
            let (tabs, into) = bridges(piece, room, [across, down], hollow);
            let least = if plan.count() > 1 || room.rails { 2 } else { 0 };
            let mut sheet = copies(&plan);
            if room.rails {
                let mut frame = PolySet::from(rect(bounds.min, bounds.max));
                frame.subtract(&PolySet::from(rect(hollow.min, hollow.max)));
                sheet.append(frame);
            }
            for t in &tabs {
                sheet.push(t.1.clone());
            }
            sheet.simplify();
            plan.tabs = tabs.into_iter().map(|t| t.0).collect();
            if plan.tabs.len() < least || sheet.polygons.len() > 1 {
                return Err("There is no place for bridges that would hold the boards: parts, copper or curves are along the edges. Leave 5 mm free in two places of each side".to_owned());
            }
            plan.sheet = sheet;
            let wide = room.between.iter().zip([across, down]).filter(|(_, n)| *n > 1).map(|(g, _)| *g);
            if let Some(gap) = wide.chain(room.around).max().filter(|g| *g > GAP) {
                says.push(format!("Parts stand out over the edge, so there are up to {} mm between the boards", short(gap)));
            }
            if into <= 0 && !plan.tabs.is_empty() {
                let rest = short(HOLE / 2 - into);
                says.push(format!("Copper lies close to the edge, so the holes sit {rest} mm further out than usual. File the edges smooth after breaking"));
            }
        }
    }
    let copper = Side::ALL.map(|s| piece.copper_to(s)).into_iter().min().unwrap_or(0);
    if copper < FROM_MILL {
        says.push(format!("Careful: copper lies {} mm from the edge of the board, and the mill needs {} mm", short(copper), short(FROM_MILL)));
    }
    if room.rails {
        let is_upright = rails[2] == 0;
        let (long, deep) = if is_upright { (plan.size().y, plan.size().x) } else { (plan.size().x, plan.size().y) };
        let at = |along: Nm, across: Nm| bounds.min + if is_upright { pt(across, along) } else { pt(along, across) };
        // Three marks and not four, so that nobody can put the sheet in the wrong way round.
        plan.marks = vec![at(MARK[0], MARK[1]), at(long - MARK[0], MARK[1]), at(MARK[0], deep - MARK[1])];
        plan.pins = [PIN[0], long - PIN[0]].into_iter().flat_map(|a| [at(a, PIN[1]), at(a, deep - PIN[1])]).collect();
    }
    Ok(plan)
}

/// How many bridges one side gets.
fn wanted(length: Nm) -> usize {
    match length {
        l if l < TAB + 2 * MM => 0,
        l if l < 20 * MM => 1,
        l => (l as usize).div_ceil(EVERY as usize).max(2),
    }
}

/// Places for bridges along sides that lie opposite each other, with how far in each edge is there.
fn places(piece: &Piece, sides: &[Side], into: Nm) -> Vec<(Nm, Vec<Nm>)> {
    let n = wanted(piece.length(sides[0])) as i32;
    let found = spread(piece, sides, into, n);
    // Something round can be held only in the middle.
    if found.is_empty() && n > 1 { spread(piece, sides, into, 1) } else { found }
}

/// One place in each of `n` equal parts of the sides, near its middle.
fn spread(piece: &Piece, sides: &[Side], into: Nm, n: i32) -> Vec<(Nm, Vec<Nm>)> {
    let length = piece.length(sides[0]);
    let mut found: Vec<(Nm, Vec<Nm>)> = Vec::new();
    for i in 0..n {
        let part = length / n;
        let middle = part * i + part / 2;
        let steps = ((part - TAB) / 2 / (MM / 4)).max(0);
        let near = (0..=steps).flat_map(|s| [middle + s * MM / 4, middle - s * MM / 4]);
        let place = near.into_iter().find_map(|at| {
            let depths: Option<Vec<Nm>> = sides.iter().map(|&s| piece.holds(s, at, TAB, into, DEEPEST)).collect();
            Some((at, depths?))
        });
        found.extend(place);
    }
    found
}

type Bridges = Vec<(Tab, Ring)>;

/// All bridges with their outlines, and how far their holes reach into the boards.
fn bridges(piece: &Piece, room: Room, count: [usize; 2], hollow: Rect) -> (Bridges, Nm) {
    let mut best: (Bridges, Nm) = (Vec::new(), 0);
    // The deeper the holes, the smoother the edge that stays.
    for into in [300_000, 200_000, 100_000, 0, -100_000, -250_000] {
        let all = bridges_with(piece, room, count, hollow, into);
        if all.len() > best.0.len() {
            best = (all, into);
        }
    }
    best
}

fn bridges_with(piece: &Piece, room: Room, [across, down]: [usize; 2], hollow: Rect, into: Nm) -> Bridges {
    let mut out = Vec::new();
    let (size, first) = (piece.size(), piece.bounds.min);
    let step = pt(size.x + room.between[0], size.y + room.between[1]);
    let turned = |is_upright: bool, p: Pt| if is_upright { p } else { pt(p.y, p.x) };
    // `from` and `to` are the edges, or the strip if there is no board on that side.
    let mut add = |is_upright: bool, along: Nm, from: (Nm, bool), to: (Nm, bool)| {
        let mut holes = Vec::new();
        let out_by = HOLE / 2 - into;
        for (edge, sign) in [(from, 1), (to, -1)] {
            if edge.1 {
                holes.extend((-2..=2).map(|n| turned(is_upright, pt(edge.0 + sign * out_by, along + n * PITCH))));
            }
        }
        // It has to overlap where the edge is a little round.
        let over = |is_board: bool| if is_board { MM * 4 / 10 } else { MM / 10 };
        let a = turned(is_upright, pt(from.0 - over(from.1), along - TAB / 2));
        let b = turned(is_upright, pt(to.0 + over(to.1), along + TAB / 2));
        let ends = [from.0, to.0].map(|x| turned(is_upright, pt(x, along)));
        out.push((Tab { from: ends[0], to: ends[1], holes }, rect(a, b)));
    };
    for (is_upright, sides, n, others) in [
        (true, [Side::Left, Side::Right], across as i32, down as i32),
        (false, [Side::Top, Side::Bottom], down as i32, across as i32),
    ] {
        let read = |p: Pt| turned(is_upright, p);
        let (size, first, step) = (read(size), read(first), read(step));
        let between = if n > 1 { places(piece, &[sides[1], sides[0]], into) } else { Vec::new() };
        let ends = if room.rails { sides.map(|s| places(piece, &[s], into)) } else { [Vec::new(), Vec::new()] };
        let (low, high) = (read(hollow.min).x, read(hollow.max).x);
        for other in (0..others).map(|o| first.y + step.y * o) {
            for i in 0..n - 1 {
                let left = first.x + step.x * i + size.x;
                let right = first.x + step.x * (i + 1);
                for (at, deep) in &between {
                    add(is_upright, other + at, (left - deep[0], true), (right + deep[1], true));
                }
            }
            for (at, deep) in &ends[0] {
                add(is_upright, other + at, (low, false), (first.x + deep[0], true));
            }
            for (at, deep) in &ends[1] {
                let last = first.x + step.x * (n - 1) + size.x;
                add(is_upright, other + at, (last - deep[0], true), (high, false));
            }
        }
    }
    out
}
