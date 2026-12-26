//! Antennas that send together, in words: how far their beam can be steered and what that costs.

use crate::chart::beams;
use ecad_advice::Advisor;
use ecad_antenna::{Antenna, Array, Beam, Beams, Options};
use ecad_board::Board;
use ecad_channel::SURFACE;

/// The angles that are told if none is asked for.
const ANGLES: [f64; 5] = [0.0, 15.0, 30.0, 45.0, 60.0];
/// More than this part of the wave coming back is a warning: 10 dB.
const FAIR: f64 = 0.316;

/// Antennas that send together, with what is known of them.
pub struct Row {
    pub beams: Beams,
    /// The names of the antennas, in the order of the array.
    pub names: Vec<String>,
    pub hertz: f64,
    /// What they are made on.
    insulation: String,
    /// By way and by angle.
    pub steered: Vec<Vec<Beam>>,
}

fn decibels(power: f64) -> f64 {
    10.0 * power.max(1e-9).log10()
}

/// The band of patches, if nothing tells it: a hundredth to each side of where they should ring by their size.
pub fn band_by_size(advisor: &Advisor, a: &Antenna) -> Option<[f64; 2]> {
    a.guess(advisor).map(|f| [0.99 * f, 1.01 * f])
}

/// What an antenna is called: by the plug that feeds it, or by its own part.
pub fn name(board: &Board, a: &Antenna) -> Option<String> {
    let part = a.plug.or(a.part)?;
    Some(board.footprints[part as usize].reference().to_owned()).filter(|n| !n.is_empty())
}

impl Row {
    /// Follows one of them with its neighbours, and steers all of them. That takes a minute or a few. `at` is one
    /// more angle to steer to.
    pub fn of(
        advisor: &Advisor,
        board: &Board,
        all: &[&Antenna],
        array: &Array,
        band: [f64; 2],
        step: Option<f64>,
        at: Option<f64>,
        goes_on: &mut dyn FnMut(f64) -> bool,
    ) -> Result<Row, String> {
        let hertz = (band[0] * band[1]).sqrt();
        let options = Options {
            from: 0.85 * hertz,
            to: 1.15 * hertz,
            step,
            case: [None, None],
            surface: SURFACE,
            listen: Vec::new(),
        };
        let beams = array.solve(advisor, board, all, options, hertz, goes_on)?;
        let net = |a: &Antenna| board.nets[a.net.0 as usize].trim_start_matches('/').to_owned();
        let names = array.members.iter().map(|&i| name(board, all[i]).unwrap_or_else(|| net(all[i]))).collect();
        let angles: Vec<f64> = at.map_or(ANGLES.to_vec(), |a| vec![0.0, a]);
        let steered = (0..array.ways.len()).map(|w| angles.iter().map(|&a| beams.steer(w, a)).collect()).collect();
        let insulation = insulation(advisor, all[array.members[0]]).unwrap_or_default();
        Ok(Row { beams, names, hertz, insulation, steered })
    }

    /// What it is, in one line.
    pub fn title(&self) -> String {
        let array = self.beams.array();
        let steps: Vec<String> = (0..array.ways.len()).map(|w| format!("{:.2} mm", array.step(w))).collect();
        let (first, last) = (&self.names[0], &self.names[self.names.len() - 1]);
        format!("{} antennas alike, {first} to {last}, {} apart, sending together at {:.3} GHz", self.names.len(), steps.join(" and "), self.hertz / 1e9)
    }

    pub fn way(&self, way: usize) -> &'static str {
        let [x, y] = self.beams.array().ways[way].map(f64::abs);
        if y < 0.02 * x {
            "To the right"
        } else if x < 0.02 * y {
            "Downwards"
        } else {
            "Along the row"
        }
    }

    /// Where one of them fits best with the others beside it, in hertz, and what comes back there, in decibels.
    pub fn best(&self) -> (f64, f64) {
        let seen = &self.beams.seen;
        let all = seen.hertz.iter().zip(&seen.back).map(|(&f, b)| (f, b.magnitude()));
        let (at, least) = all.min_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((self.hertz, 1.0));
        (at, 2.0 * decibels(least))
    }

    /// The most important thing, and whether it is good.
    pub fn head(&self) -> (String, bool) {
        let (at, _) = self.best();
        let all = || self.steered.iter().flatten();
        let good = |b: &&Beam| b.back < FAIR && (b.at - b.wanted).abs() < 3.0 && b.side.is_none_or(|s| s.0 < 0.5);
        let straight = &self.steered[0][0];
        let far = all().filter(good).map(|b| b.wanted.abs()).fold(None, |m: Option<f64>, a| Some(m.map_or(a, |m| m.max(a))));
        match far {
            Some(a) if a > 0.0 => (format!("The beam has {:.1} dBi and can be steered by {a:.0} degrees", decibels(straight.gain)), true),
            Some(_) => (format!("The beam has {:.1} dBi straight ahead, but steering it costs a lot", decibels(straight.gain)), false),
            None => (format!("They don't fit well at {:.3} GHz: the best match is at {:.3} GHz", self.hertz / 1e9, at / 1e9), false),
        }
    }

    /// All the rest, a sentence each.
    pub fn about(&self) -> Vec<String> {
        let array = self.beams.array();
        let (at, back) = self.best();
        let mut out = vec![format!("{}. A percent more permittivity makes the frequency about half a percent lower.", self.insulation)];
        out.extend(self.beams.remarks.iter().map(|r| format!("{r}.")));
        out.push(format!("One of them, with the others beside it, fits best at {:.3} GHz, where {back:.1} dB come back.", at / 1e9));
        let next = 2.0 * decibels(self.beams.coupling());
        out.push(format!("Its strongest neighbour gets {next:.0} dB of what it sends."));
        for w in 0..array.ways.len() {
            let to = self.way(w).to_lowercase();
            out.push(match array.limit(w, self.hertz) {
                Some(a) => format!("Steered {to} by {a:.0} degrees or more, a second beam as strong shows up at the other side, as they are {:.2} waves apart.", array.step(w) * self.hertz / 2.997_924_58e11),
                None => format!("Steered {to}, no second beam as strong shows up at any angle."),
            });
        }
        out
    }

    /// The phase that each antenna has to be fed with for a beam, by its name, from 0 to 360 degrees.
    pub fn phases(&self, way: usize, beam: &Beam) -> Vec<(String, f64)> {
        let array = self.beams.array();
        let long = array.step(way);
        let start = array.places[0];
        let along = |p: &[f64; 2]| ((p[0] - start[0]) * array.ways[way][0] + (p[1] - start[1]) * array.ways[way][1]) / long;
        self.names.iter().zip(&array.places).map(|(n, p)| (n.clone(), (beam.phase * along(p) / long).rem_euclid(360.0))).collect()
    }

    pub fn how_sure() -> Vec<String> {
        vec![
            "All are taken to send equally strong and to have the same neighbours; those at the ends have fewer, so side lobes are a little stronger in truth.".to_owned(),
            "The permittivity on the maker's sheet is a few percent off at these frequencies. Measure one antenna first.".to_owned(),
        ]
    }

    /// The strength by angle, as SVG.
    pub fn picture(&self, way: usize) -> String {
        beams(&format!("{} antennas at {:.3} GHz, {}", self.names.len(), self.hertz / 1e9, self.way(way).to_lowercase()), &self.steered[way])
    }
}

/// One line for each beam, below [`HEADER`].
pub fn line(beam: &Beam) -> String {
    let side = beam.side.map_or("      none".to_owned(), |(s, at)| format!("{:5.1} at {at:4.0}", decibels(s)));
    format!(
        "{:6.0}  {:6.1}  {:6.1}  {:6.1}  {side}  {:7.1}  {:7.0}",
        beam.wanted, beam.at, decibels(beam.gain), beam.width, 2.0 * decibels(beam.back), beam.phase,
    )
}

pub const HEADER: &str = "wanted   really  dBi     wide    side lobe     back dB  phase step";

/// The insulation under patches, as the board says.
pub fn insulation(advisor: &Advisor, a: &Antenna) -> Option<String> {
    let (thick, permittivity, loss) = a.over(advisor)?;
    let is_usual = (4.2..=4.8).contains(&permittivity);
    let doubt = if is_usual { ", which is plain FR4. If it is another material, set it in the stack of the board first" } else { "" };
    Some(format!("Calculated on {thick:.3} mm of insulation with a permittivity of {permittivity:.2} and a loss of {loss:.4}{doubt}"))
}
