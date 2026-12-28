//! A place in a window to draw on, with a view of its own: for the windows that draw symbols and
//! footprints. Places are in nanometres, with y down.

use crate::input::Button;
use crate::theme::{self, Color};
use crate::ui::{Area, Ui};
use ecad_geom::{Pt, pt};

/// How near the pointer has to be to something, in points.
pub(crate) const NEAR: f32 = 7.0;

pub(crate) type Corner = [f64; 2];

#[derive(Default)]
pub(crate) struct Canvas {
    pub area: Area,
    /// Points for a nanometre, and what is in the middle. `None` until it is known what to show.
    view: Option<(f64, Corner)>,
    /// Where the view is held.
    held: Option<[f32; 2]>,
    /// The least and the most points for a nanometre.
    limits: [f64; 2],
}

impl Canvas {
    pub fn new(limits: [f64; 2]) -> Canvas {
        Canvas { limits, ..Canvas::default() }
    }

    /// Takes the place it has now. The view stays while one draws, and shows all of `points` if there
    /// is none yet. Around them stays some room, and no more than `most` points for a nanometre.
    pub fn lie(&mut self, area: Area, points: impl Iterator<Item = Corner>, least: f64, most: f64) {
        self.area = area;
        if self.view.is_some() {
            return;
        }
        let all = points.fold(None, |all: Option<[f64; 4]>, [x, y]| {
            let [a, b, c, d] = all.unwrap_or([x, y, x, y]);
            Some([a.min(x), b.min(y), c.max(x), d.max(y)])
        });
        let [a, b, c, d] = all.unwrap_or_default();
        let (w, h) = ((c - a).max(least) * 1.12 + least, (d - b).max(least) * 1.12 + least);
        let k = (f64::from(area.w) / w).min(f64::from(area.h) / h).min(most);
        self.view = Some((k, [(a + c) / 2.0, (b + d) / 2.0]));
    }

    /// Next time it shows all again.
    pub fn show_all(&mut self) {
        self.view = None;
    }

    pub fn scale(&self) -> f64 {
        self.view.map_or(1e-5, |v| v.0)
    }

    fn middle(&self) -> [f64; 2] {
        self.view.map_or([0.0; 2], |v| v.1)
    }

    pub fn to_screen(&self, [x, y]: Corner) -> [f32; 2] {
        let (k, m, a) = (self.scale(), self.middle(), self.area);
        [((x - m[0]) * k) as f32 + a.x + a.w / 2.0, ((y - m[1]) * k) as f32 + a.y + a.h / 2.0]
    }

    /// The next place on a grid.
    pub fn place(&self, [x, y]: [f32; 2], grid: i32) -> Pt {
        let (k, m, a) = (self.scale(), self.middle(), self.area);
        let one = |v: f32, middle: f32, m: f64| {
            let v = f64::from(v - middle) / k + m;
            ((v / f64::from(grid)).round() * f64::from(grid)) as i32
        };
        pt(one(x, a.x + a.w / 2.0, m[0]), one(y, a.y + a.h / 2.0, m[1]))
    }

    /// The wheel and the middle button move the view.
    pub fn go(&mut self, ui: &Ui) {
        let (Some(at), Some((k, m))) = (ui.input.pointer, self.view) else { return };
        let is_over = ui.hovers(self.area);
        if is_over && ui.input.scroll != 0.0 {
            let to = (k * f64::from(ui.input.scroll / 240.0).exp()).clamp(self.limits[0], self.limits[1]);
            // What is under the pointer stays there.
            let a = self.area;
            let off = [f64::from(at[0] - a.x - a.w / 2.0), f64::from(at[1] - a.y - a.h / 2.0)];
            self.view = Some((to, [0, 1].map(|i| m[i] + off[i] / k - off[i] / to)));
        }
        if is_over && ui.input.pressed == Some(Button::Middle) {
            self.held = Some(at);
        }
        if let Some(from) = &mut self.held {
            let by = [at[0] - from[0], at[1] - from[1]];
            *from = at;
            self.view = Some((k, [0, 1].map(|i| m[i] - f64::from(by[i]) / k)));
        }
        if ui.input.released == Some(Button::Middle) {
            self.held = None;
        }
    }

    /// A point at each place of a grid, or of a wider one if they were too close.
    pub fn dots(&self, ui: &mut Ui, grid: i32, back: Color) {
        let (k, m, area) = (self.scale(), self.middle(), self.area);
        let mut grid = f64::from(grid);
        while grid * k < 7.0 {
            grid *= 10.0;
        }
        let step = grid * k;
        let dot = theme::QUIET.on(back).fade(0.45);
        let first = |from: f32, size: f32, m: f64| {
            let start = m - f64::from(size) / 2.0 / k;
            let at = (start / grid).ceil() * grid;
            (from + ((at - start) * k) as f32, (f64::from(size) / step) as i32)
        };
        let ((x0, nx), (y0, ny)) = (first(area.x, area.w, m[0]), first(area.y, area.h, m[1]));
        for i in 0..=nx {
            for j in 0..=ny {
                let at = [x0 + (f64::from(i) * step) as f32, y0 + (f64::from(j) * step) as f32];
                ui.bar(at, [0.0, 0.0], 0.6, dot);
            }
        }
    }

    pub fn stroke(&self, ui: &mut Ui, corners: &[Corner], width: f32, color: Color) {
        let all: Vec<[f32; 2]> = corners.iter().map(|p| self.to_screen(*p)).collect();
        all.windows(2).for_each(|w| ui.line(w[0], w[1], width, color));
    }

    /// The area between two places on the screen.
    pub fn between(a: [f32; 2], b: [f32; 2]) -> Area {
        Area::new(a[0].min(b[0]), a[1].min(b[1]), (a[0] - b[0]).abs(), (a[1] - b[1]).abs())
    }

    /// How far the pointer is from a line, in points.
    pub fn to_line(&self, at: [f32; 2], corners: &[Corner]) -> f32 {
        let all: Vec<[f32; 2]> = corners.iter().map(|p| self.to_screen(*p)).collect();
        all.windows(2).map(|w| beside(at, w[0], w[1])).fold(f32::MAX, f32::min)
    }
}

pub(crate) fn far([ax, ay]: [f32; 2], [bx, by]: [f32; 2]) -> f32 {
    (ax - bx).hypot(ay - by)
}

/// How far a place is from a line.
fn beside(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let long = dx * dx + dy * dy;
    let t = if long > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / long).clamp(0.0, 1.0) } else { 0.0 };
    far(p, [a[0] + t * dx, a[1] + t * dy])
}

pub(crate) fn float(p: Pt) -> Corner {
    [f64::from(p.x), f64::from(p.y)]
}

/// Places on an arc through three points, or a straight line if they are in one.
fn on_arc(a: Corner, m: Corner, b: Corner) -> Vec<Corner> {
    let d = 2.0 * (a[0] * (m[1] - b[1]) + m[0] * (b[1] - a[1]) + b[0] * (a[1] - m[1]));
    if d.abs() < 1.0 {
        return vec![a, b];
    }
    let s = |p: Corner| p[0] * p[0] + p[1] * p[1];
    let c = [
        (s(a) * (m[1] - b[1]) + s(m) * (b[1] - a[1]) + s(b) * (a[1] - m[1])) / d,
        (s(a) * (b[0] - m[0]) + s(m) * (a[0] - b[0]) + s(b) * (m[0] - a[0])) / d,
    ];
    let angle = |p: Corner| (p[1] - c[1]).atan2(p[0] - c[0]);
    let turn = std::f64::consts::TAU;
    let (from, r) = (angle(a), (a[0] - c[0]).hypot(a[1] - c[1]));
    let (to, over) = ((angle(b) - from).rem_euclid(turn), (angle(m) - from).rem_euclid(turn));
    let whole = if over <= to { to } else { to - turn };
    (0..=32).map(|i| from + whole * f64::from(i) / 32.0).map(|t| [c[0] + r * t.cos(), c[1] + r * t.sin()]).collect()
}

/// The corners of what a shape looks like, by the words that files have for it.
pub(crate) fn outline(what: &str, points: &[Pt]) -> Vec<Corner> {
    match (what, points) {
        ("rectangle" | "text_box" | "rect", &[a, b]) => [a, pt(b.x, a.y), b, pt(a.x, b.y), a].map(float).to_vec(),
        ("circle", &[m, on]) => {
            let (m, on) = (float(m), float(on));
            let r = (on[0] - m[0]).hypot(on[1] - m[1]);
            let at = |i| f64::from(i) / 48.0 * std::f64::consts::TAU;
            (0..=48).map(at).map(|t| [m[0] + r * t.cos(), m[1] + r * t.sin()]).collect()
        }
        ("arc", &[a, m, b]) => on_arc(float(a), float(m), float(b)),
        ("poly", all) => all.iter().chain(all.first()).copied().map(float).collect(),
        (_, all) => all.iter().copied().map(float).collect(),
    }
}
