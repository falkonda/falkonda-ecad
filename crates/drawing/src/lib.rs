//! Drawings of a board on paper, made by themselves: one for the board house with sizes, layers and
//! holes, and one for each side with parts on it that shows where each of them goes.
//!
//! Sheets, lines, letters and scales follow ISO 5457, 128, 3098 and 5455, the title block ISO 7200.

mod bends;
mod facts;
mod parts;
mod plate;
mod sheet;
mod table;

use ecad_board::{Board, Layer};
use ecad_paper::{Page, pdf, svg};
use ecad_scene::{Scene, TABLE, Word};
use sheet::Sheet;

const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

/// One sheet of paper.
pub struct Drawing {
    pub title: String,
    /// In millimetres.
    pub size: [f64; 2],
    scene: Scene,
    words: Vec<Word>,
}

/// All drawings of a board, the one for the board house first. `date` is as `2026-12-28`.
pub fn drawings(board: &Board, name: &str, date: &str) -> Vec<Drawing> {
    let sides = [Layer::F_CU, Layer::B_CU].into_iter().filter(|s| parts::has_parts(board, *s));
    let sides: Vec<Layer> = sides.collect();
    let about = facts::About::new(board, name, date);
    // How a board that bends is made comes before where its parts go.
    let own = if ecad_flex::Flex::of(board).is_none() { 1 } else { 2 };
    let count = own + sides.len();
    let mut out = vec![plate::draw(board, &about, count)];
    out.extend(bends::draw(board, &about, [2, count]));
    out.extend(sides.iter().enumerate().map(|(i, s)| parts::draw(board, *s, &about, [i + 1 + own, count])));
    out.into_iter().map(finished).collect()
}

fn finished(sheet: Sheet) -> Drawing {
    let (scene, words) = sheet.canvas.finish();
    Drawing { title: sheet.title, size: sheet.size, scene, words }
}

impl Drawing {
    fn page(&self) -> Page<'_> {
        let [w, h] = self.size.map(|v| ecad_geom::round(v * 1e6));
        Page {
            scene: &self.scene,
            paints: vec![(TABLE, BLACK)],
            paper: None,
            area: ecad_geom::Rect { min: ecad_geom::pt(0, 0), max: ecad_geom::pt(w, h) },
            scale: 1.0,
            flipped: false,
            title: self.title.clone(),
            depth: 0,
            words: self.words.clone(),
            links: Vec::new(),
            frame: None,
        }
    }

    pub fn svg(&self) -> String {
        svg(&self.page())
    }

    /// Everything that is written on it.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        self.words.iter().map(|w| w.text.as_str())
    }
}

/// One file with a page for each drawing.
pub fn as_pdf(all: &[Drawing]) -> Vec<u8> {
    pdf(&all.iter().map(Drawing::page).collect::<Vec<_>>())
}
