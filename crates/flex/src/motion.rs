/// Where a stiff piece ends up: turned, then shifted. Lengths are millimetres; x goes right, y goes up on the front
/// and z towards who looks at the front.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Motion {
    /// Where the three axes end up.
    pub axes: [[f64; 3]; 3],
    pub shift: [f64; 3],
}

impl Motion {
    pub const NONE: Motion = Motion { axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], shift: [0.0; 3] };

    pub fn direction(&self, d: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|i| (0..3).map(|k| self.axes[k][i] * d[k]).sum())
    }

    pub fn point(&self, p: [f64; 3]) -> [f64; 3] {
        let d = self.direction(p);
        std::array::from_fn(|i| d[i] + self.shift[i])
    }

    /// First `inner`, then this one.
    pub fn after(&self, inner: &Motion) -> Motion {
        Motion { axes: inner.axes.map(|a| self.direction(a)), shift: self.point(inner.shift) }
    }

    /// The other way round.
    pub fn back(&self) -> Motion {
        let axes = std::array::from_fn(|k| std::array::from_fn(|i| self.axes[i][k]));
        let turned = Motion { axes, shift: [0.0; 3] };
        Motion { shift: turned.direction(self.shift.map(|v| -v)), ..turned }
    }

    /// Turns a level direction up towards z by an angle in radians, or down if it is below zero, and puts `from`
    /// to `to`.
    pub(crate) fn tilt([x, y]: [f64; 2], angle: f64, from: [f64; 3], to: [f64; 3]) -> Motion {
        let (sin, cos) = angle.sin_cos();
        // What goes along `x, y` and what goes up are turned, and the rest stays.
        let turned = |v: [f64; 3]| {
            let (level, up) = (v[0] * x + v[1] * y, v[2]);
            let (more, high) = (level * (cos - 1.0) - up * sin, level * sin + up * cos);
            [v[0] + more * x, v[1] + more * y, high]
        };
        let axes = Motion::NONE.axes.map(turned);
        let at = turned(from);
        Motion { axes, shift: std::array::from_fn(|i| to[i] - at[i]) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_near(a: [f64; 3], b: [f64; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9)
    }

    #[test]
    fn tilts_and_goes_back() {
        let quarter = std::f64::consts::FRAC_PI_2;
        let m = Motion::tilt([1.0, 0.0], quarter, [5.0, 0.0, 0.0], [5.0, 0.0, 1.0]);
        assert!(is_near(m.point([5.0, 2.0, 0.0]), [5.0, 2.0, 1.0]));
        assert!(is_near(m.point([8.0, 0.0, 0.0]), [5.0, 0.0, 4.0]));
        assert!(is_near(m.point([5.0, 0.0, 1.0]), [4.0, 0.0, 1.0]));
        let slant = Motion::tilt([0.6, 0.8], -0.3, [1.0, 2.0, 3.0], [4.0, 5.0, 6.0]);
        let p = [7.0, -3.0, 2.0];
        assert!(is_near(slant.back().point(slant.point(p)), p));
        assert!(is_near(m.after(&slant).point(p), m.point(slant.point(p))));
        // Turning up by one axis is a turn, not a mirror.
        let [a, b, c] = slant.axes;
        let cross = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        assert!(is_near(cross, c));
    }
}
