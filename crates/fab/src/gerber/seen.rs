//! What the Gerber files show, as shapes instead of text, for the other formats that factories take.
//! They hold the same copper that way, whatever the format.

use super::aperture::{Kind, OutlineKind};
use super::attribute::{Function, Meta};
use super::{GerberOptions, Shared, layer};
use ecad_board::{Board, Layer};
use ecad_geom::{Nm, Pt};
use ecad_poly::Ring;
use rayon::prelude::*;

/// Lengths are nanometres, and y goes down as in the board's file.
#[derive(Clone, PartialEq, Debug)]
pub struct Object {
    pub what: What,
    pub purpose: Purpose,
    /// Empty if it is on none.
    pub net: String,
    /// Reference and number of the pad it is.
    pub pad: Option<(String, String)>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum What {
    Flash(Flash),
    /// Drawn with a round pen.
    Line(Nm, Path),
    /// Filled. Holes are joined to the edge by a line to and fro.
    Area(Path),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Flash {
    pub at: Pt,
    pub shape: Shape,
    /// Counter-clockwise in degrees.
    pub turn: f64,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Shape {
    Circle(Nm),
    /// A square that stands on a corner, by its diagonal.
    Diamond(Nm),
    Rect(Pt),
    /// With half circles at the ends of its longer side.
    Oval(Pt),
    /// Size and radius of the corners.
    RoundRect(Pt, Nm),
    /// Corners around the middle, not turned.
    Outline(Ring),
}

#[derive(Clone, PartialEq, Default, Debug)]
pub struct Path {
    pub start: Pt,
    pub steps: Vec<Step>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Step {
    pub to: Pt,
    /// The middle of an arc, and whether it goes clockwise as seen from the front.
    pub arc: Option<(Pt, bool)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Purpose {
    Pad,
    Via,
    Fiducial,
    /// Tracks and fills.
    Conductor,
    Other,
}

impl From<Function> for Purpose {
    fn from(f: Function) -> Purpose {
        match f {
            Function::ViaPad => Purpose::Via,
            Function::GlobalFiducial | Function::LocalFiducial => Purpose::Fiducial,
            Function::Conductor | Function::NonConductor => Purpose::Conductor,
            Function::ComponentPad
            | Function::SmdPad
            | Function::BgaPad
            | Function::ConnectorPad
            | Function::WasherPad
            | Function::HeatsinkPad
            | Function::TestPad
            | Function::CastellatedPad => Purpose::Pad,
            _ => Purpose::Other,
        }
    }
}

/// Everything on a layer, in the order in which the Gerber file has it.
pub fn drawn(board: &Board, layers: &[Layer]) -> Vec<Vec<Object>> {
    let shared = Shared::new(board, GerberOptions::default());
    layers.par_iter().map(|l| layer::seen(&shared, *l)).collect()
}

/// Watches the writer.
#[derive(Default)]
pub struct Watch {
    pub objects: Vec<Object>,
    is_area: bool,
    pen: Nm,
    function: Function,
    net: String,
    pad: Option<(String, String)>,
}

impl Watch {
    pub fn about(&mut self, meta: &Meta) {
        self.function = meta.function;
        self.net = meta.owner.net.unwrap_or("").to_owned();
        self.pad = meta.owner.pad.map(|p| (p.part.to_owned(), p.number.to_owned()));
    }

    /// A pen without an owner.
    pub fn pen(&mut self, width: Nm) {
        self.pen = width;
    }

    pub fn area(&mut self, is_area: bool) {
        self.is_area = is_area;
    }

    fn push(&mut self, what: What) {
        let (purpose, net, pad) = (self.function.into(), self.net.clone(), self.pad.clone());
        self.objects.push(Object { what, purpose, net, pad });
    }

    pub fn begin(&mut self, start: Pt) {
        let path = Path { start, steps: Vec::new() };
        self.push(if self.is_area { What::Area(path) } else { What::Line(self.pen, path) });
    }

    pub fn step(&mut self, to: Pt, arc: Option<(Pt, bool)>) {
        if let Some(What::Line(_, path) | What::Area(path)) = self.objects.last_mut().map(|o| &mut o.what) {
            path.steps.push(Step { to, arc });
        }
    }

    pub fn flash(&mut self, at: Pt, kind: Kind, size: Pt, radius: Nm, turn: f64) {
        let shape = match kind {
            Kind::Pen | Kind::Circle => Shape::Circle(size.x),
            Kind::Diamond => Shape::Diamond(size.x),
            Kind::Rect | Kind::TurnedRect => Shape::Rect(size),
            Kind::Oval | Kind::TurnedOval => Shape::Oval(size),
            Kind::RoundRect => Shape::RoundRect(size, radius),
        };
        self.push(What::Flash(Flash { at, shape, turn }));
    }

    pub fn flash_outline(&mut self, at: Pt, _: OutlineKind, corners: Ring, turn: f64) {
        // Some outlines say a corner twice, or the first one again at the end.
        let mut corners = corners;
        corners.dedup();
        while corners.len() > 1 && corners.first() == corners.last() {
            corners.pop();
        }
        self.push(What::Flash(Flash { at, shape: Shape::Outline(corners), turn }));
    }
}
