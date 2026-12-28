//! Lines, areas and texts put on a sheet of paper one by one, for drawings that are no copy of a
//! board. Lengths are millimetres on the paper, y goes down.

use crate::page::{Line, put_text, style};
use crate::sink::{Memory, Sink};
use crate::{Scene, Source, TABLE, Word};
use ecad_board::{HAlign, LayerSet, NetId, VAlign};
use ecad_geom::{Pt, Vec2};

type P2 = [f64; 2];

pub struct Canvas {
    sink: Sink,
    words: Vec<Word>,
}

/// How a text stands at its place.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Stand {
    /// Of a large letter.
    pub height: f64,
    /// Degrees, to the left.
    pub angle: f64,
    pub across: HAlign,
    pub along: VAlign,
    pub is_bold: bool,
}

impl Stand {
    /// Begins at its place, with its middle at that height.
    pub fn left(height: f64) -> Stand {
        Stand { height, angle: 0.0, across: HAlign::Left, along: VAlign::Center, is_bold: false }
    }

    pub fn middle(height: f64) -> Stand {
        Stand { across: HAlign::Center, ..Stand::left(height) }
    }

    pub fn bold(self) -> Stand {
        Stand { is_bold: true, ..self }
    }
}

fn nm(p: P2) -> Pt {
    Vec2::new(p[0] * 1e6, p[1] * 1e6).round()
}

fn line(text: &str, at: P2, s: Stand) -> Line<'_> {
    let size = nm([s.height, s.height]);
    let pen = ecad_text::pen_width(size, None, s.is_bold);
    Line { text, at: nm(at), angle: s.angle, h_align: s.across, v_align: s.along, size, pen, italic: false, spacing: 1.0 }
}

impl Default for Canvas {
    fn default() -> Canvas {
        Canvas::new()
    }
}

impl Canvas {
    pub fn new() -> Canvas {
        let mut sink = Sink::new();
        sink.begin(Source::Frame(0), NetId(0));
        Canvas { sink, words: Vec::new() }
    }

    pub fn line(&mut self, points: &[P2], pen: f64) {
        self.sink.polyline(TABLE, points.iter().map(|p| nm(*p)), nm([pen, 0.0]).x);
    }

    /// A closed line.
    pub fn ring(&mut self, points: &[P2], pen: f64) {
        let whole: Vec<P2> = points.iter().chain(points.first()).copied().collect();
        self.line(&whole, pen);
    }

    pub fn circle(&mut self, [x, y]: P2, radius: f64, pen: f64) {
        let steps = 48;
        let on = |i: i32| {
            let (sin, cos) = (f64::from(i) * std::f64::consts::TAU / f64::from(steps)).sin_cos();
            [x + radius * cos, y + radius * sin]
        };
        self.ring(&(0..steps).map(on).collect::<Vec<_>>(), pen);
    }

    /// Filled.
    pub fn area(&mut self, points: &[P2]) {
        self.sink.polygon(TABLE, points.iter().map(|p| nm(*p)).collect());
    }

    pub fn text(&mut self, text: &str, at: P2, stand: Stand) {
        put_text(&mut self.sink, Some(&mut self.words), TABLE, &line(text, at, stand), 0);
    }

    /// How long a text is.
    pub fn width(text: &str, height: f64) -> f64 {
        let s = Stand::left(height);
        let l = line(text, [0.0; 2], s);
        ecad_text::bounds(text, Pt::default(), &style(&l)).size().0 as f64 / 1e6
    }

    pub fn finish(self) -> (Scene, Vec<Word>) {
        (Sink::finish(vec![self.sink], LayerSet::EMPTY, &mut Memory::default()), self.words)
    }
}
