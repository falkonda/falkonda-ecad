//! Things drawn as far out as a click can get, a metre to each side. Files can hold them too.

use ecad_board::Geometry;
use ecad_geom::{Angle, Arc, Nm, pt};
use ecad_poly::Fit;
use ecad_shape::polygon::Curves;

const FAR: Nm = 1_000_000_000;

#[test]
fn what_is_drawn_far_out_is_cut_at_the_last_coordinate() {
    let (a, b) = (pt(-FAR, -FAR), pt(FAR, FAR));
    let all = [
        Geometry::Line(a, b),
        Geometry::Arc(Arc { start: a, mid: pt(FAR, -FAR), end: b }),
        // Its edge is 2.8 m away from its middle, more than a coordinate can say.
        Geometry::Circle { center: a, radius: Nm::MAX },
        Geometry::Rect { a, b, radius: 0, angle: Angle(0.0) },
        Geometry::Rect { a, b, radius: 1_000_000, angle: Angle(30.0) },
    ];
    for fit in [Fit::Inside, Fit::Outside] {
        for (i, g) in all.iter().enumerate() {
            for filled in [false, true] {
                let out = Curves { max_error: 5_000, fit }.drawing(g, 100_000, filled, 200_000);
                assert!(!out.is_empty(), "{i}, filled: {filled}");
            }
        }
    }
}
