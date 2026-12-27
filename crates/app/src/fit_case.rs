//! The board does what its case asks for: a size, how tall parts may be, and where its plugs have to
//! be. A program around this one hands that over, as the case is made there.

use crate::app::App;
use crate::document::Target;
use crate::layers::Made;
use crate::shapes::{New, Shaping, draw, outside_of};
use ecad_arrange::FIELD;
pub use ecad_arrange::Wish as Place;
pub use ecad_arrange::wish::Spot;
use ecad_arrange::wish::wish;
use ecad_board::{Board, EditError, Footprint};
use ecad_geom::{MM, Nm};
use ecad_sexpr::NodeId;

const LABEL: &str = "Fit the board to its case";
/// Sizes that differ by less than this are the same, in millimetres.
const SAME: f64 = 0.005;

/// What a case asks of its board, in millimetres. What it says nothing about stays.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Order {
    /// Width and height of the board.
    pub size: Option<[f64; 2]>,
    /// How tall parts may be on the front and on the back.
    pub tall: [Option<f64>; 2],
    /// Parts by their reference, and where each has to be.
    pub places: Vec<(String, Place)>,
}

/// The parts of a board that are to go elsewhere, with their new place.
fn wanted(board: &Board, order: &Order) -> Vec<(NodeId, String)> {
    let of = |f: &Footprint| order.places.iter().find(|p| p.0 == f.reference()).map(|p| p.1);
    let has = |f: &Footprint, new: &Place| wish(f).is_some_and(|w| w.as_ref() == Ok(new));
    let all = board.footprints.iter().filter_map(|f| Some((f, of(f)?)));
    all.filter(|(f, new)| !has(f, new)).map(|(f, new)| (f.node, new.to_string())).collect()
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
            .places
            .iter()
            .map(|p| p.0.clone())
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
            _ => self.fit_by_hand(edge.as_ref(), places, &moved, had),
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
        moved: &[NodeId],
        had: Vec<NodeId>,
    ) -> Result<(), EditError> {
        let Some(doc) = &mut self.doc else { return Ok(()) };
        if let Some(new) = edge {
            doc.change(LABEL, |e| draw(e, new).map(|(nodes, _)| Some(nodes)))?;
            self.after_change();
        }
        self.write_places(LABEL, places, edge.is_some());
        let Some(doc) = &self.doc else { return Ok(()) };
        if ecad_finish::is_open(&doc.board) {
            self.tell("The board has the size for its case".to_owned(), false);
            return Ok(());
        }
        let out: Vec<NodeId> =
            outside_of(&doc.board).into_iter().filter(|n| !had.contains(n)).collect();
        let all = doc.board.footprints.iter().enumerate();
        let all = all.filter(|(_, f)| moved.contains(&f.node) || out.contains(&f.node));
        let (stay, go): (Vec<_>, Vec<_>) = all.partition(|(_, f)| f.locked);
        let locked: Vec<String> = stay.iter().map(|(_, f)| f.reference().to_owned()).collect();
        let go: Vec<Target> = go.iter().map(|(i, _)| Target::Part(*i as u32)).collect();
        if !go.is_empty() {
            self.select(go);
            self.place_all();
        }
        match &*locked {
            [] if edge.is_some() => {
                self.tell("The board has the size for its case".to_owned(), false)
            }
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
