//! Areas of a board that forbid something.

use ecad_board::{Keepout, Layer};
use ecad_edit::values::quoted;
use ecad_geom::{Pt, format_mm};

/// An area where some things must not be.
#[derive(Clone, Debug)]
pub struct KeepOut {
    pub corners: Vec<Pt>,
    pub layers: Vec<Layer>,
    pub no: Keepout,
    pub name: String,
}

impl KeepOut {
    /// No tracks, vias and copper areas: what most need it for. Pads and parts may be there.
    pub const USUAL: Keepout = Keepout { tracks: true, vias: true, copper: true, pads: false, footprints: false };

    /// Writes it as in a board file. The layers get the names of the file with `Edit::layer_name`.
    pub fn text(&self, layer_name: impl Fn(Layer) -> String) -> String {
        let word = |on: bool| if on { "not_allowed" } else { "allowed" };
        let points: Vec<String> =
            self.corners.iter().map(|p| format!("(xy {} {})", format_mm(p.x), format_mm(p.y))).collect();
        let layers: Vec<String> = self.layers.iter().map(|l| quoted(&layer_name(*l))).collect();
        let name = if self.name.is_empty() { String::new() } else { format!("(name {}) ", quoted(&self.name)) };
        format!(
            "(zone (layers {}) {name}(hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25) \
             (filled_areas_thickness no) (keepout (tracks {}) (vias {}) (pads {}) (copperpour {}) (footprints {})) \
             (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts {})))",
            layers.join(" "),
            word(self.no.tracks),
            word(self.no.vias),
            word(self.no.pads),
            word(self.no.copper),
            word(self.no.footprints),
            points.join(" "),
        )
    }
}
