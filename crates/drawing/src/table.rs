//! Tables and lists of notes.

use crate::sheet::{HAIR, LETTER, P2, THIN, Sheet};
use ecad_scene::{Canvas, Stand};

const ROW: f64 = 5.5;
const PAD: f64 = 1.8;

/// Rows of texts under a head.
#[derive(Clone, PartialEq, Debug)]
pub struct Table {
    pub title: String,
    pub head: Vec<&'static str>,
    pub rows: Vec<Vec<String>>,
}

impl Table {
    fn columns(&self) -> Vec<f64> {
        let width = |i: usize| {
            let cells = self.rows.iter().filter_map(|r| r.get(i)).map(|c| Canvas::width(c, LETTER));
            cells.fold(Canvas::width(self.head[i], LETTER), f64::max) + 2.0 * PAD
        };
        (0..self.head.len()).map(width).collect()
    }

    pub fn size(&self) -> P2 {
        [self.columns().iter().sum(), ROW * (self.rows.len() as f64 + 2.0)]
    }

    /// Draws it with its upper left corner here.
    pub fn draw(&self, sheet: &mut Sheet, [x, y]: P2) {
        let c = &mut sheet.canvas;
        c.text(&self.title, [x, y + ROW / 2.0], Stand::left(LETTER).bold());
        let top = y + ROW;
        let columns = self.columns();
        let (right, bottom) = (x + columns.iter().sum::<f64>(), top + ROW * (self.rows.len() as f64 + 1.0));
        for i in 0..=self.rows.len() + 1 {
            let y = top + ROW * i as f64;
            let is_strong = i <= 1 || i == self.rows.len() + 1;
            c.line(&[[x, y], [right, y]], if is_strong { THIN } else { HAIR });
        }
        let mut left = x;
        for (i, width) in columns.iter().enumerate() {
            c.line(&[[left, top], [left, bottom]], if i == 0 { THIN } else { HAIR });
            c.text(self.head[i], [left + PAD, top + ROW / 2.0], Stand::left(LETTER));
            for (n, row) in self.rows.iter().enumerate() {
                if let Some(text) = row.get(i) {
                    c.text(text, [left + PAD, top + ROW * (n as f64 + 1.5)], Stand::left(LETTER));
                }
            }
            left += width;
        }
        c.line(&[[right, top], [right, bottom]], THIN);
    }
}

/// Numbered lines, broken where the room ends.
pub struct Notes(pub Vec<String>);

const LINE: f64 = 4.4;
const NUMBER: f64 = 6.0;

impl Notes {
    fn lines(&self, width: f64) -> Vec<Vec<String>> {
        let one = |note: &String| {
            let mut lines = vec![String::new()];
            for word in note.split(' ') {
                let last = lines.last_mut().expect("there is one");
                let longer = if last.is_empty() { word.to_owned() } else { format!("{last} {word}") };
                if last.is_empty() || Canvas::width(&longer, LETTER) <= width - NUMBER {
                    *last = longer;
                } else {
                    lines.push(word.to_owned());
                }
            }
            lines
        };
        self.0.iter().map(one).collect()
    }

    pub fn height(&self, width: f64) -> f64 {
        ROW + LINE * self.lines(width).iter().map(Vec::len).sum::<usize>() as f64 + self.0.len() as f64
    }

    pub fn draw(&self, sheet: &mut Sheet, [x, y]: P2, width: f64) {
        let c = &mut sheet.canvas;
        c.text("Notes", [x, y + ROW / 2.0], Stand::left(LETTER).bold());
        let mut at = y + ROW + LINE / 2.0;
        for (i, lines) in self.lines(width).iter().enumerate() {
            c.text(&format!("{}.", i + 1), [x, at], Stand::left(LETTER));
            for line in lines {
                c.text(line, [x + NUMBER, at], Stand::left(LETTER));
                at += LINE;
            }
            at += 1.0;
        }
    }
}
