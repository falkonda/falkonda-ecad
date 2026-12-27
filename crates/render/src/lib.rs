//! Draws a scene, on the graphics card (feature `card`) or on the processor.
//!
//! Each layer is first drawn as plain coverage, so that shapes that overlap within a layer stay
//! one even colour, and then coloured and laid over the layers below.

#[cfg(feature = "card")]
mod card;
pub mod look;
mod picture;
mod soft;
#[cfg(feature = "card")]
mod textures;

#[cfg(feature = "card")]
pub use card::{Error, IMAGE_FORMAT, Model, Renderer, open};
pub use soft::image;

use ecad_board::Layer;
use ecad_geom::{Pt, Rect, pt};
use ecad_scene::Surface;

/// Which part of the board is seen, and how large.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct View {
    pub center: Pt,
    /// Pixels per nanometre.
    pub scale: f64,
    /// Seen from the back.
    pub flipped: bool,
    pub width: u32,
    pub height: u32,
    /// Lines are drawn at least this wide, in pixels. At 0 they have their true width.
    pub thinnest: f32,
}

impl View {
    /// Shows all of `area` with a margin around it.
    pub fn fit(area: Rect, width: u32, height: u32) -> View {
        let (w, h) = area.size();
        let scale = if area.is_empty() {
            1e-5
        } else {
            0.94 * (width as f64 / w.max(1) as f64).min(height as f64 / h.max(1) as f64)
        };
        let mid = |a: i32, b: i32| ((a as i64 + b as i64) / 2) as i32;
        let center = if area.is_empty() {
            pt(0, 0)
        } else {
            pt(mid(area.min.x, area.max.x), mid(area.min.y, area.max.y))
        };
        View { center, scale, flipped: false, width, height, thinnest: 0.0 }
    }
}

/// One layer of the picture, from the bottom up.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Paint {
    pub surface: Surface,
    /// Red, green, blue and opacity, 0 to 1, as on screen.
    pub color: [f32; 4],
    pub only: Only,
}

/// What of a surface is drawn.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Only {
    #[default]
    All,
    /// Pads, which stay bare where the rest is covered.
    Pads,
}

impl Paint {
    pub const fn new(surface: Surface, color: [f32; 4]) -> Paint {
        Paint { surface, color, only: Only::All }
    }
}

/// What holds nothing but words. Where lines have a least width, words that are too small to be read
/// would become thick bars, so they fade instead.
fn is_words(s: Surface) -> bool {
    matches!(s, Surface::Ink(ink, _) if ink.is_words())
}

/// Pads are only told from the rest where one looks at them.
fn is_outer(s: Surface) -> bool {
    matches!(s, Surface::Layer(Layer::F_CU | Layer::B_CU))
}
