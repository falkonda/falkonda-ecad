//! The paper: its frame and title block, and what fits on it.

use crate::facts::About;
use ecad_scene::{Canvas, Stand};

pub type P2 = [f64; 2];

pub const THICK: f64 = 0.5;
pub const THIN: f64 = 0.25;
pub const HAIR: f64 = 0.13;
pub const LETTER: f64 = 2.5;
pub const LARGE: f64 = 3.5;
const LEFT: f64 = 20.0;
const EDGE: f64 = 10.0;
/// The title block.
const BLOCK: P2 = [180.0, 43.0];
pub const GAP: f64 = 8.0;

/// A4 stands and the others lie.
pub const PAPERS: [(&str, P2); 5] =
    [("A4", [210.0, 297.0]), ("A3", [420.0, 297.0]), ("A2", [594.0, 420.0]), ("A1", [841.0, 594.0]), ("A0", [1189.0, 841.0])];
/// Larger than it is, or smaller.
const SCALES: [(f64, f64); 11] = [
    (20.0, 1.0),
    (10.0, 1.0),
    (5.0, 1.0),
    (2.0, 1.0),
    (1.0, 1.0),
    (1.0, 2.0),
    (1.0, 5.0),
    (1.0, 10.0),
    (1.0, 20.0),
    (1.0, 50.0),
    (1.0, 100.0),
];

/// So much on paper for each millimetre of the board.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Scale(f64, f64);

impl Scale {
    pub fn factor(self) -> f64 {
        self.0 / self.1
    }

    pub fn text(self) -> String {
        format!("{}:{}", self.0, self.1)
    }

    /// The largest at which this has room, but none above `most`.
    pub fn fitting(size: P2, room: P2, most: f64) -> Scale {
        let fits = |s: &Scale| {
            s.factor() <= most && size[0] * s.factor() <= room[0] && size[1] * s.factor() <= room[1]
        };
        let last = SCALES[SCALES.len() - 1];
        SCALES.map(|(a, b)| Scale(a, b)).into_iter().find(fits).unwrap_or(Scale(last.0, last.1))
    }
}

/// A box on the paper.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Area {
    pub min: P2,
    pub max: P2,
}

impl Area {
    pub fn size(&self) -> P2 {
        [self.max[0] - self.min[0], self.max[1] - self.min[1]]
    }

    pub fn middle(&self) -> P2 {
        [(self.min[0] + self.max[0]) / 2.0, (self.min[1] + self.max[1]) / 2.0]
    }

    /// Takes a strip off its right side.
    pub fn cut_right(&mut self, width: f64) -> Area {
        let x = self.max[0] - width;
        let strip = Area { min: [x, self.min[1]], max: self.max };
        self.max[0] = x - GAP;
        strip
    }
}

pub struct Sheet {
    pub canvas: Canvas,
    pub title: String,
    pub size: P2,
}

/// The room inside the frame, above the title block, of a paper.
pub fn room(paper: P2) -> Area {
    Area {
        min: [LEFT + GAP / 2.0, EDGE + GAP / 2.0],
        max: [paper[0] - EDGE - GAP / 2.0, paper[1] - EDGE - BLOCK[1] - GAP / 2.0],
    }
}

impl Sheet {
    /// A paper with its frame and title block filled in.
    pub fn new((paper, size): (&str, P2), title: &str, about: &About, scale: Scale, [number, count]: [usize; 2]) -> Sheet {
        let mut c = Canvas::new();
        let (right, bottom) = (size[0] - EDGE, size[1] - EDGE);
        c.ring(&[[LEFT, EDGE], [right, EDGE], [right, bottom], [LEFT, bottom]], THICK);
        let (x, y) = (right - BLOCK[0], bottom - BLOCK[1]);
        c.line(&[[x, bottom], [x, y], [right, y]], THICK);
        // Three rows, as on the workshop drawings of parts.
        const ROWS: [f64; 4] = [0.0, 17.0, 29.0, 43.0];
        let mut cell = |x0: f64, x1: f64, row: usize, head: &str, text: &str, height: f64| {
            let (top, bottom) = (y + ROWS[row], y + ROWS[row + 1]);
            let (x0, x1) = (x + x0, x + x1);
            c.line(&[[x0, top], [x0, bottom]], THIN);
            c.line(&[[x0, top], [x1, top]], if row == 0 { THICK } else { THIN });
            c.text(head, [x0 + 1.5, top + 2.6], Stand::left(1.8));
            let room = x1 - x0 - 3.0;
            let width = Canvas::width(text, height);
            let height = if width > room { height * room / width } else { height };
            c.text(text, [x0 + 1.5, (top + bottom) / 2.0 + 1.6], Stand::left(height));
        };
        cell(0.0, 154.0, 0, "Title", &about.name, 7.0);
        cell(154.0, 180.0, 0, "Revision", &about.revision, 5.0);
        cell(0.0, 52.0, 1, "Board", &about.made_of, LARGE);
        cell(52.0, 78.0, 1, "Unit", "mm", LARGE);
        cell(78.0, 104.0, 1, "Scale", &scale.text(), LARGE);
        cell(104.0, 143.0, 1, "Drawn by", &about.company, LARGE);
        cell(143.0, 180.0, 1, "Date", &about.date, LARGE);
        cell(0.0, 104.0, 2, "Drawing", title, LARGE);
        cell(104.0, 143.0, 2, "Sheet", &format!("{number} / {count}"), LARGE);
        cell(143.0, 180.0, 2, "Paper", paper, LARGE);
        Sheet { canvas: c, title: title.to_owned(), size }
    }

    /// An arrow with its tip here, that points along `way`.
    fn arrow(&mut self, tip: P2, [dx, dy]: P2) {
        let (long, half) = (3.0, 0.5);
        let back = [tip[0] - dx * long, tip[1] - dy * long];
        self.canvas.area(&[tip, [back[0] - dy * half, back[1] + dx * half], [back[0] + dy * half, back[1] - dx * half]]);
    }

    /// A size between two points at the same height or beside each other, `off` away from them:
    /// below if they lie beside each other, and to the left if one is above the other.
    pub fn measure(&mut self, a: P2, b: P2, off: f64, text: &str) {
        let is_level = (a[1] - b[1]).abs() < (a[0] - b[0]).abs();
        let (from, to, way): (P2, P2, P2) = if is_level {
            let y = a[1].max(b[1]) + off;
            ([a[0].min(b[0]), y], [a[0].max(b[0]), y], [1.0, 0.0])
        } else {
            let x = a[0].min(b[0]) - off;
            ([x, a[1].min(b[1])], [x, a[1].max(b[1])], [0.0, 1.0])
        };
        for p in [a, b] {
            let past = 2.0;
            let line = if is_level { [[p[0], p[1] + 1.0], [p[0], from[1] + past]] } else { [[p[0] - 1.0, p[1]], [from[0] - past, p[1]]] };
            self.canvas.line(&line, HAIR);
        }
        let length = (to[0] - from[0]) + (to[1] - from[1]);
        let width = Canvas::width(text, LARGE);
        let back = way.map(|c| -c);
        if length > 7.0 {
            self.canvas.line(&[from, to], HAIR);
            self.arrow(from, back);
            self.arrow(to, way);
        } else {
            // The arrows come from outside.
            let out = |p: P2, s: f64| [p[0] + way[0] * s, p[1] + way[1] * s];
            self.canvas.line(&[out(from, -7.0), out(to, 7.0)], HAIR);
            self.arrow(from, way);
            self.arrow(to, back);
        }
        let middle = [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0];
        let away = 0.8 + LARGE / 2.0;
        let stand = Stand::middle(LARGE);
        if is_level {
            let at = if width < length || length > 7.0 { middle[0] } else { to[0] + 8.0 + width / 2.0 };
            self.canvas.text(text, [at, middle[1] - away], stand);
        } else {
            self.canvas.text(text, [middle[0] - away, middle[1]], Stand { angle: 90.0, ..stand });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_largest_scale_that_fits() {
        let scale = |size, room| Scale::fitting(size, room, 5.0).text();
        assert_eq!(scale([10.0, 10.0], [200.0, 200.0]), "5:1");
        assert_eq!(scale([100.0, 60.0], [200.0, 200.0]), "2:1");
        assert_eq!(scale([300.0, 60.0], [200.0, 200.0]), "1:2");
        assert_eq!(scale([1e9, 60.0], [200.0, 200.0]), "1:100");
    }
}
