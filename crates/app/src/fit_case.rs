//! The board does what its case asks for: a size, how tall parts may be, and where its plugs have to
//! be. A program around this one hands that over, as the case is made there.

use crate::app::App;
use crate::document::{Document, Target};
use crate::follow::{Followers, Way};
use crate::layers::Made;
use crate::shapes::{New, Shaping, draw, outside_of};
pub use ecad_arrange::Wish as Place;
pub use ecad_arrange::wish::Spot;
use ecad_arrange::wish::wish;
use ecad_arrange::{FIELD, Here};
use ecad_board::{Board, Edit, EditError, Footprint};
use ecad_geom::{MM, Nm, Pt, Rect, pt};
use ecad_outline::{Path, find};
use ecad_roles::{Kind, Roles};
use ecad_sexpr::NodeId;

const LABEL: &str = "Fit the board to its case";
const DONE: &str = "The board fits its case now. Save it, and the case follows";
/// Sizes that differ by less than this are the same, in millimetres.
const SAME: f64 = 0.005;

/// A plug that has to be somewhere else.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Plug {
    /// Its reference.
    pub part: String,
    pub to: Place,
    /// How far it goes along the edge where it is already, to the right or down, seen from the middle
    /// of the board.
    pub by: Option<f64>,
}

/// What a case asks of its board, in millimetres. What it says nothing about stays.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Order {
    /// Width and height of the board.
    pub size: Option<[f64; 2]>,
    /// How tall parts may be on the front and on the back.
    pub tall: [Option<f64>; 2],
    pub plugs: Vec<Plug>,
}

/// The parts of a board that are to go elsewhere, with their new place.
fn wanted(board: &Board, order: &Order) -> Vec<(NodeId, String)> {
    let of = |f: &Footprint| order.plugs.iter().find(|p| p.part == f.reference()).map(|p| p.to);
    let has = |f: &Footprint, new: &Place| wish(f).is_some_and(|w| w.as_ref() == Ok(new));
    let all = board.footprints.iter().filter_map(|f| Some((f, of(f)?)));
    all.filter(|(f, new)| !has(f, new)).map(|(f, new)| (f.node, new.to_string())).collect()
}

/// So near to an edge a screw hole belongs to it, in millimetres or as a part of the board.
const NEAR: f64 = 10.0;
const PART: f64 = 0.2;
/// So near to an edge any other part stands at it.
const AT: f64 = 1.0;

/// What goes along by itself, each with the way it goes: holes and plugs keep their distance from the
/// edge they are at, so that the screws of the case and its openings still meet them.
fn ways(doc: &Document, new: Option<Rect>, order: &Order) -> Vec<(Pt, Vec<NodeId>)> {
    let old = find(&doc.board).map(|f| f.bounds);
    let nm = |mm: f64| (mm * f64::from(MM)).round() as Nm;
    // By how much the edges move that lie before and behind.
    let goes = |at: [Nm; 2], has: [Nm; 2], gets: [Nm; 2], near: Nm| {
        let (before, behind) = (at[0] - has[0], has[1] - at[1]);
        match before.min(behind) {
            d if d > near => 0,
            d if d == before => gets[0] - has[0],
            _ => gets[1] - has[1],
        }
    };
    let roles = Roles::of(&doc.board);
    let mut all: Vec<(Pt, Vec<NodeId>)> = Vec::new();
    for (i, f) in doc.board.footprints.iter().enumerate().filter(|(_, f)| !f.locked) {
        let plug = order.plugs.iter().find(|p| p.part == f.reference());
        let mut by = pt(0, 0);
        if let (Some(old), Some(new)) = (old, new) {
            let body = doc.body(i as u32);
            let is_hole = roles.parts[i].kind == Kind::MountingHole;
            let near = |size: i64| match is_hole {
                true => nm(NEAR).min((size as f64 * PART) as Nm),
                false => nm(AT),
            };
            let (w, h) = old.size();
            by.x = goes(
                [body.min.x, body.max.x],
                [old.min.x, old.max.x],
                [new.min.x, new.max.x],
                near(w),
            );
            by.y = goes(
                [body.min.y, body.max.y],
                [old.min.y, old.max.y],
                [new.min.y, new.max.y],
                near(h),
            );
        }
        match plug.map(|p| (p.by, p.to.spot)) {
            Some((Some(mm), Some(Spot::Edge(edge, _)))) => match edge & 1 {
                0 => by.y = nm(mm),
                _ => by.x = nm(mm),
            },
            // It goes to another edge, for which somebody has to find room.
            Some(_) => continue,
            None => {}
        }
        if by == pt(0, 0) {
            continue;
        }
        match all.iter_mut().find(|a| a.0 == by) {
            Some(a) => a.1.push(f.node),
            None => all.push((by, vec![f.node])),
        }
    }
    all
}

/// Moves parts with the tracks that end on them.
fn shift(doc: &mut Document, by: Pt, nodes: &[NodeId], along: bool) -> Result<(), EditError> {
    let parts = doc.board.footprints.iter().enumerate().filter(|(_, f)| nodes.contains(&f.node));
    let parts: Vec<Target> = parts.map(|(i, _)| Target::Part(i as u32)).collect();
    let mut items = doc.items_of(&parts);
    items.sort_unstable();
    let followers = Followers::of(doc, &items);
    let mut nodes = nodes.to_vec();
    nodes.extend(followers.carried.iter().map(|&i| doc.node(Target::Item(i))));
    let way = Way { steps: &[], about: pt(0, 0), by };
    let put = |e: &mut Edit| -> Result<Option<Vec<NodeId>>, EditError> {
        followers.apply(e, &way)?;
        way.apply(e, &nodes)?;
        Ok(None)
    };
    if along { doc.change_along(LABEL, put) } else { doc.change(LABEL, put) }
}

/// Whether a part lies on another one of the same side.
fn is_on_another(doc: &Document, part: usize) -> bool {
    let all = &doc.board.footprints;
    let body = doc.body(part as u32);
    let is_on = |(i, f): (usize, &Footprint)| {
        let other = doc.body(i as u32);
        let is_apart = body.max.x <= other.min.x
            || other.max.x <= body.min.x
            || body.max.y <= other.min.y
            || other.max.y <= body.min.y;
        i != part && f.side == all[part].side && !is_apart
    };
    all.iter().enumerate().any(is_on)
}

impl App {
    /// Fits the board to its case, as soon as it is read.
    pub fn fit_case(&mut self, order: Order) {
        self.order = Some(order);
        self.fit_to_case();
    }

    /// Whether a case waits for the board to be read.
    pub fn is_to_follow(&self) -> bool {
        self.order.is_some()
    }

    pub(crate) fn fit_to_case(&mut self) {
        if self.order.is_none() || self.is_loading() || self.is_loading_other() {
            return;
        }
        if self.on_schematic() {
            self.switch();
        }
        let Some(order) = self.order.take() else { return };
        if self.doc.as_ref().is_none_or(|d| d.is_schematic()) {
            return self.tell("There is no board yet that could follow its case".to_owned(), true);
        }
        if self.refuses() || self.whole_is_in_the_way() {
            return;
        }
        self.drop_tool();
        self.cancel_move();
        self.fit_to(&order);
    }

    fn fit_to(&mut self, order: &Order) {
        let Some(doc) = &self.doc else { return };
        let shaping = Shaping::of(doc);
        let (edge, is_odd) = match (order.size, shaping.found.as_ref()) {
            (None, _) => (None, false),
            (Some(size), Some(found)) => {
                let now = [found.bounds.size().0, found.bounds.size().1]
                    .map(|v| v as f64 / f64::from(MM));
                let is_same = now.iter().zip(size).all(|(a, b)| (a - b).abs() < SAME);
                match shaping.form {
                    _ if is_same => (None, false),
                    Some(form) => (Some(form), false),
                    None => (None, true),
                }
            }
            (Some(_), None) => (shaping.form, false),
        };
        let edge = edge.zip(order.size).map(|(form, size)| {
            let [w, h] = size.map(|v| (v * f64::from(MM)).round() as Nm);
            let form = form.pulled(w, h);
            New { paths: form.paths(shaping.center_for(form.extent().1)), is_all: false }
        });
        let had = outside_of(&doc.board);
        let missing: Vec<String> = order
            .plugs
            .iter()
            .map(|p| p.part.clone())
            .filter(|r| !doc.board.footprints.iter().any(|f| f.reference() == *r))
            .collect();

        let mut is_limit = false;
        for (side, mm) in order.tall.iter().enumerate() {
            if mm.is_none() || shaping.heights[side] == *mm {
                continue;
            }
            if let Err(e) = ecad_arrange::tall::limit(&doc.board.path, side, *mm) {
                return self.tell(format!("The project file could not be written: {e}"), true);
            }
            is_limit = true;
        }
        let places = wanted(&doc.board, order);
        let moved: Vec<NodeId> = places.iter().map(|p| p.0).collect();
        if is_limit {
            self.check_again();
        }

        let (made, layers) = (self.made(), self.own_layers());
        let fit = |b: &mut Board| -> Result<(), EditError> {
            let places = wanted(b, order);
            if edge.is_none() && places.is_empty() {
                return Ok(());
            }
            b.edit(LABEL, |e| {
                if let Some(new) = &edge {
                    draw(e, new)?;
                }
                places.iter().try_for_each(|(node, to)| e.set_field(*node, FIELD, to))
            })
        };
        if edge.is_none() && moved.is_empty() {
            if let [one, ..] = &*missing {
                return self.tell(format!("{one} is not on this board any more"), true);
            }
            let text = match (is_odd, is_limit) {
                (true, _) => "This board has a shape of its own. Change its edge yourself: press O",
                (_, true) => "How tall parts may be is noted. The board has the right size",
                _ => "The board fits its case already",
            };
            return self.tell(text.to_owned(), is_odd);
        }
        let done = match made {
            // What we made ourselves is made anew, all of it. The places go to the schematic first.
            Some(Made::Whole(again)) => {
                self.write_places(LABEL, places, false);
                self.make_in_shape(again, fit, layers)
            }
            Some(Made::Placed(origin)) => {
                self.write_places(LABEL, places, false);
                let mut base = Board::clone(&origin.base);
                fit(&mut base).map(|()| self.place_on(base, origin))
            }
            _ => self.fit_by_hand(edge.as_ref(), places, order, had),
        };
        if let Err(e) = done {
            return self.tell(format!("{LABEL} did not work: {e}"), true);
        }
        if is_odd {
            let text = "The plugs move. The shape is one of its own: press O to change it";
            self.tell(text.to_owned(), true);
        } else if let [one, ..] = &*missing {
            self.tell(format!("{one} is not on this board any more"), true);
        }
    }

    /// Somebody worked on this board: only what has to move does.
    fn fit_by_hand(
        &mut self,
        edge: Option<&New>,
        places: Vec<(NodeId, String)>,
        order: &Order,
        had: Vec<NodeId>,
    ) -> Result<(), EditError> {
        let Some(doc) = &mut self.doc else { return Ok(()) };
        let ways = ways(doc, edge.and_then(|new| new.paths.first()).map(Path::bounds), order);
        if let Some(new) = edge {
            doc.change(LABEL, |e| draw(e, new).map(|_| Some(Vec::new())))?;
        }
        let mut along = edge.is_some();
        for (by, nodes) in ways {
            shift(doc, by, &nodes, along)?;
            along = true;
        }
        if along {
            self.after_change();
        }
        self.write_places(LABEL, places, along);
        if let Some(all) = self.doc.as_ref().map(|d| d.outline()).filter(|_| edge.is_some()) {
            self.camera.fly(all, self.insets(), 1.0);
        }
        let Some(doc) = &self.doc else { return Ok(()) };
        if ecad_finish::is_open(&doc.board) {
            self.tell(DONE.to_owned(), false);
            return Ok(());
        }
        let out: Vec<NodeId> =
            outside_of(&doc.board).into_iter().filter(|n| !had.contains(n)).collect();
        let all = doc.board.footprints.iter().enumerate();
        // What could not simply go along, or came to stand on something, gets a place around the others.
        let here = Here::of(&doc.board);
        let is_wanted = |i: usize, f: &Footprint| {
            let plug = order.plugs.iter().find(|p| p.part == f.reference());
            plug.is_some_and(|p| {
                here.as_ref().is_none_or(|h| !h.holds(f, &p.to)) && p.by.is_none_or(|_| f.locked)
                    || is_on_another(doc, i)
            })
        };
        let all = all.filter(|(i, f)| is_wanted(*i, f) || out.contains(&f.node));
        let (stay, go): (Vec<_>, Vec<_>) = all.partition(|(_, f)| f.locked);
        let locked: Vec<String> = stay.iter().map(|(_, f)| f.reference().to_owned()).collect();
        let go: Vec<Target> = go.iter().map(|(i, _)| Target::Part(*i as u32)).collect();
        let is_placing = !go.is_empty();
        if is_placing {
            self.select(go);
            self.place_all();
        }
        match &*locked {
            [] if along && !is_placing => self.tell(DONE.to_owned(), false),
            [] => {}
            all => {
                let (is, it) = if all.len() == 1 { ("is", "it") } else { ("are", "them") };
                let text = format!("{} {is} locked. Press Shift L to unlock {it}", all.join(", "));
                self.tell(text, true);
            }
        }
        Ok(())
    }
}
