//! Pictures that are part of a design, at the size they are seen.

use ecad_project::Picture;

/// A picture at some size, its colours multiplied with their opacity.
pub(crate) struct Level {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Level {
    pub fn new(p: &Picture) -> Option<Level> {
        let mut pixels = p.pixels().to_vec();
        for c in pixels.chunks_exact_mut(4) {
            let a = c[3] as u32;
            for v in &mut c[..3] {
                *v = ((*v as u32 * a + 127) / 255) as u8;
            }
        }
        (!pixels.is_empty()).then_some(Level { width: p.width, height: p.height, pixels })
    }

    pub fn half(&self) -> Level {
        let (width, height) = ((self.width / 2).max(1), (self.height / 2).max(1));
        let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
        for y in 0..height {
            let rows = [y * 2, (y * 2 + 1).min(self.height - 1)];
            for x in 0..width {
                let columns = [x * 2, (x * 2 + 1).min(self.width - 1)];
                for i in 0..4 {
                    let at =
                        |y: u32, x: u32| (y as usize * self.width as usize + x as usize) * 4 + i;
                    let all =
                        rows.iter().flat_map(|&y| columns.map(|x| self.pixels[at(y, x)] as u32));
                    pixels.push(((all.sum::<u32>() + 2) / 4) as u8);
                }
            }
        }
        Level { width, height, pixels }
    }

    /// The colour at a place from 0 to 1, mixed from the four pixels around it.
    pub fn at(&self, at: [f64; 2]) -> [f32; 4] {
        let place = |v: f64, count: u32| {
            let v = (v * f64::from(count) - 0.5).clamp(0.0, f64::from(count - 1));
            (v as usize, (v as usize + 1).min(count as usize - 1), v.fract() as f32)
        };
        let ((left, right, x), (top, bottom, y)) = (place(at[0], self.width), place(at[1], self.height));
        let pixel = |x: usize, y: usize, i: usize| f32::from(self.pixels[(y * self.width as usize + x) * 4 + i]);
        let row = |y: usize, i: usize| pixel(left, y, i) * (1.0 - x) + pixel(right, y, i) * x;
        [0, 1, 2, 3].map(|i| (row(top, i) * (1.0 - y) + row(bottom, i) * y) / 255.0)
    }
}
