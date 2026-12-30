//! A supply as a circuit: what is between its parts and ground, and what a current makes of it.

use ecad_board::NetId;
use ecad_copper::{Loops, Plate};
use ecad_sim::Complex;
use std::collections::HashMap;
use std::f64::consts::TAU;

/// The current of a chip doesn't go up and down for ever, but some turns in a row. Without this,
/// filters of a coil and a capacitor would look far too bad.
const FADES: f64 = 0.1;
/// From here on fast currents only use the skin of the copper, in hertz.
const SKIN: f64 = 3.5e6;
/// Below this, areas of copper are at the same voltage all over, in hertz.
const SLOW: f64 = 8e6;
/// Above so many times its speed a regulator doesn't answer any more.
const GIVES_UP: f64 = 3.0;
/// Stands for the part of a place that is an area of copper.
pub(crate) const AREA: u32 = u32::MAX - 1;

/// Something between two places, or between one and ground.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Link {
    Series {
        ohms: f64,
        henries: f64,
        farads: f64,
    },
    /// `ohms` for steady currents, and as much as `most` for fast ones.
    Bead {
        ohms: f64,
        most: f64,
    },
    Regulator {
        gain: f64,
        growth: f64,
        speed: f64,
    },
}

impl Link {
    /// What flows through it at one volt that turns and grows by `s`.
    pub(crate) fn gives(self, s: Complex) -> Complex {
        let one: Complex = 1.0.into();
        match self {
            Link::Series { ohms, henries, farads } => {
                let mut sum = Complex::from(ohms.max(1e-5)) + s * henries.into();
                if farads > 0.0 {
                    sum += one / (s * farads.into());
                }
                one / sum
            }
            Link::Bead { ohms, most } => {
                // Coil and resistance of the core are alike at about 60 MHz.
                let coil = s * (most / (TAU * 6e7)).into();
                one / (Complex::from(ohms) + coil * most.into() / (coil + most.into()))
            }
            Link::Regulator { gain, growth, speed } => {
                (Complex::from(gain) + Complex::from(growth) / s)
                    / (one + s / (GIVES_UP * speed).into())
            }
        }
    }

    /// Whether steady current flows through it.
    pub(crate) fn is_steady(self) -> bool {
        !matches!(self, Link::Series { farads, .. } if farads > 0.0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Brings {
    Nothing,
    /// Capacitors, for a short time.
    Fast,
    Steady,
}

/// A supply as a circuit.
#[derive(Clone, Default)]
pub(crate) struct Web {
    /// By part and net: the place, and its pads.
    pub places: Vec<(u32, NetId)>,
    index: HashMap<(u32, NetId), usize>,
    pub links: Vec<(usize, Option<usize>, Link)>,
    pub coppers: Vec<(Vec<usize>, Loops)>,
    /// Areas of copper as capacitors against ground.
    pub plates: Vec<(usize, Plate)>,
    /// The same without places for areas, for slow currents.
    slow: Option<Box<Web>>,
}

impl Web {
    pub(crate) fn place(&mut self, part: u32, net: NetId) -> usize {
        *self.index.entry((part, net)).or_insert_with(|| {
            self.places.push((part, net));
            self.places.len() - 1
        })
    }

    pub fn find(&self, part: u32, net: NetId) -> Option<usize> {
        self.index.get(&(part, net)).copied()
    }

    /// Adds the copper of a net. `own` are its places, in the order of `loops`.
    pub fn lay(&mut self, net: NetId, mut own: Vec<usize>, loops: Loops) {
        for &plate in &loops.plates {
            self.places.push((AREA, net));
            own.push(self.places.len() - 1);
            self.plates.push((self.places.len() - 1, plate));
        }
        self.coppers.push((own, loops));
    }

    /// Gets ready for many frequencies. Places of areas come after all others, so all numbers stay.
    pub fn prepare(&mut self) {
        let parts = self.places.len() - self.plates.len();
        if self.plates.is_empty() || self.places[..parts].iter().any(|p| p.0 == AREA) {
            return;
        }
        let mut slow = Web { places: self.places[..parts].to_vec(), ..Web::default() };
        slow.links.clone_from(&self.links);
        for (own, loops) in &self.coppers {
            let (count, kept) = (loops.count, loops.count - loops.plates.len());
            let mut growth = loops.growth.clone();
            for out in (kept..count).rev() {
                let row: Vec<f64> = growth[out * count..][..out].to_vec();
                let own = growth[out * count + out];
                for (i, value) in row.iter().enumerate().filter(|_| own > 0.0) {
                    let factor = value / own;
                    let line = growth[i * count..][..out].iter_mut();
                    line.zip(&row).for_each(|(a, b)| *a -= factor * b);
                }
            }
            let growth = (0..kept).flat_map(|i| growth[i * count..][..kept].iter().copied());
            let (growth, own) = (growth.collect(), own[..kept].to_vec());
            // What the areas hold is spread over all that is on them.
            let farads: f64 = loops.plates.iter().map(|p| p.farads).sum();
            let lost: f64 = loops.plates.iter().map(|p| p.farads * p.loss).sum();
            if farads > 0.0 {
                let plate = Plate { farads: farads / kept as f64, loss: lost / farads };
                slow.plates.extend(own.iter().map(|&place| (place, plate)));
            }
            let loops = Loops { count: kept, growth, ratio: loops.ratio, plates: Vec::new() };
            slow.coppers.push((own, loops));
        }
        self.slow = Some(Box::new(slow));
    }

    /// Changes what is between places.
    pub fn change(&mut self, change: &dyn Fn(&mut Vec<(usize, Option<usize>, Link)>)) {
        change(&mut self.links);
        if let Some(slow) = &mut self.slow {
            change(&mut slow.links);
        }
    }

    /// For each place, what brings current to it: nothing, only capacitors, or something steady.
    pub(crate) fn brings(&self) -> Vec<Brings> {
        let mut of: Vec<usize> = (0..self.places.len()).collect();
        fn top(of: &mut [usize], mut i: usize) -> usize {
            while of[i] != i {
                of[i] = of[of[i]];
                i = of[i];
            }
            i
        }
        let mut join = |a: usize, b: usize| {
            let (a, b) = (top(&mut of, a), top(&mut of, b));
            of[a] = b;
        };
        for (own, loops) in &self.coppers {
            for (i, &a) in own.iter().enumerate() {
                let row = &loops.growth[i * loops.count..][..i];
                row.iter().zip(own).filter(|l| *l.0 != 0.0).for_each(|(_, &b)| join(a, b));
            }
        }
        for &(a, b, _) in &self.links {
            b.into_iter().for_each(|b| join(a, b));
        }
        let mut brings = vec![Brings::Nothing; self.places.len()];
        for &(a, b, link) in &self.links {
            if b.is_none() {
                let a = top(&mut of, a);
                let own = if link.is_steady() { Brings::Steady } else { Brings::Fast };
                brings[a] = brings[a].max(own);
            }
        }
        (0..self.places.len()).map(|i| brings[top(&mut of, i)]).collect()
    }

    /// The voltages at `at` for a current of 1 A into each of `from`, one row for each of these.
    /// The current goes up and down `hertz` times a second, for ever or only some times in a row.
    pub fn solve(&self, hertz: f64, fades: bool, from: &[usize], at: &[usize]) -> Vec<Vec<Complex>> {
        match &self.slow {
            Some(slow) if hertz < SLOW => slow.solve_all(hertz, fades, from, at),
            _ => self.solve_all(hertz, fades, from, at),
        }
    }

    fn solve_all(
        &self,
        hertz: f64,
        fades: bool,
        from: &[usize],
        at: &[usize],
    ) -> Vec<Vec<Complex>> {
        let n = self.places.len();
        let s = turning(hertz, fades);
        // Places that somebody asks for come last. Then only the last corner of the matrix is needed
        // for the answers.
        let mut is_asked = vec![false; n];
        from.iter().chain(at).for_each(|&i| is_asked[i] = true);
        let mut row_of = vec![0; n];
        let (others, asked): (Vec<usize>, Vec<usize>) = (0..n).partition(|&i| !is_asked[i]);
        let first = others.len();
        others.iter().chain(&asked).enumerate().for_each(|(row, &i)| row_of[i] = row);
        // The lower half of a matrix that is the same along both sides of its diagonal.
        let mut m = vec![Complex::default(); n * n];
        for i in 0..n {
            m[i * n + i] = 1e-9.into();
        }
        for (own, loops) in &self.coppers {
            let factor = copper_gives(loops, hertz, s);
            for (i, a) in own.iter().map(|&a| row_of[a]).enumerate() {
                for (j, b) in own.iter().map(|&b| row_of[b]).enumerate().filter(|b| b.1 <= a) {
                    m[a * n + b] += factor * loops.growth[i * loops.count + j].into();
                }
            }
        }
        for &(a, plate) in &self.plates {
            m[row_of[a] * n + row_of[a]] += plate_gives(plate, s);
        }
        for &(a, b, link) in &self.links {
            let (a, gives) = (row_of[a], link.gives(s));
            m[a * n + a] += gives;
            if let Some(b) = b.map(|b| row_of[b]) {
                m[b * n + b] += gives;
                m[a.max(b) * n + a.min(b)] -= gives;
            }
        }
        // Into a lower half with ones on its diagonal, and what stands on the diagonal.
        let mut own = vec![Complex::default(); n];
        for i in 0..n {
            let (above, row) = m.split_at_mut(i * n);
            for j in 0..i {
                let other = &above[j * n..j * n + j];
                let done = dot(&row[..j], other);
                row[j] -= done;
            }
            let mut sum = row[i];
            for j in 0..i {
                let scaled = row[j] / own[j];
                sum -= scaled * row[j];
                row[j] = scaled;
            }
            own[i] = sum;
        }
        let column = |&from: &usize| {
            let from = row_of[from];
            let mut x = vec![Complex::default(); n];
            x[from] = 1.0.into();
            for i in from + 1..n {
                let done = dot(&m[i * n + from..i * n + i], &x[from..i]);
                x[i] -= done;
            }
            x[from..].iter_mut().zip(&own[from..]).for_each(|(x, own)| *x = *x / *own);
            for i in (first..n).rev() {
                let value = x[i];
                for (x, factor) in x[first..i].iter_mut().zip(&m[i * n + first..i * n + i]) {
                    *x -= *factor * value;
                }
            }
            at.iter().map(|&a| x[row_of[a]]).collect()
        };
        from.iter().map(column).collect()
    }
}

/// What makes the impedance at a place what it is.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub enum Cause {
    /// A capacitor is too small there.
    Small(u32),
    /// The body of a capacitor and the way to it are a coil.
    Coil(u32),
    /// The resistance of a capacitor.
    Resists(u32),
    /// The way from the copper of the supply into a chip.
    Way(u32),
    /// The areas of copper themselves, as coils and as capacitors.
    Areas,
    /// What the power comes from or through: a regulator, a bead, a coil, a cable.
    Feeds(u32),
}

impl Cause {
    pub fn part(self) -> Option<u32> {
        match self {
            Cause::Small(p) | Cause::Coil(p) | Cause::Resists(p) | Cause::Way(p) => Some(p),
            Cause::Feeds(p) => Some(p),
            Cause::Areas => None,
        }
    }

    /// In a few words. `name` gives the name of a part.
    pub fn says(self, name: &dyn Fn(u32) -> String) -> String {
        match self {
            Cause::Small(p) => format!("{}, which is too small there", name(p)),
            Cause::Coil(p) => format!("the way through {}", name(p)),
            Cause::Resists(p) => format!("the resistance of {}", name(p)),
            Cause::Way(p) => format!("the way into {} itself", name(p)),
            Cause::Areas => "the copper areas".to_owned(),
            Cause::Feeds(p) => format!("what comes through {}", name(p)),
        }
    }

    /// Why an impedance is as high as it is, from all its causes.
    pub fn all_say(causes: &[(Cause, f64)], name: &dyn Fn(u32) -> String) -> String {
        const SEEN: f64 = 0.15;
        if let [(a, x), (b, y), ..] = causes
            && x * y < 0.0
            && x.abs().min(y.abs()) > 0.8
        {
            // One of them is a coil there and the other a capacitor.
            let short = |c: &Cause| match c {
                Cause::Small(p) => name(*p),
                c => c.says(name),
            };
            return format!("{} and {} ring with each other", short(a), short(b));
        }
        let mut told: Vec<String> = Vec::new();
        for (cause, share) in causes.iter().filter(|c| c.1 > SEEN).take(3) {
            let part = format!(" ({:.0} %)", 100.0 * share.min(1.0));
            told.push(cause.says(name) + if *share > 0.95 { "" } else { &part });
        }
        match told.is_empty() {
            true => "many things together".to_owned(),
            false => told.join(", "),
        }
    }
}

impl Web {
    /// What makes the impedance at each of some places, the largest first. All shares together are 1.
    /// Where two ring with each other, theirs are large and have opposite signs.
    pub fn causes(&self, hertz: f64, at: &[usize]) -> Vec<Vec<(Cause, f64)>> {
        let all: Vec<usize> = (0..self.places.len()).collect();
        let volts = self.solve_all(hertz, true, at, &all);
        at.iter().zip(&volts).map(|(&at, volts)| self.causes_at(hertz, at, volts)).collect()
    }

    /// `volts` is what 1 A into the place makes at all others.
    fn causes_at(&self, hertz: f64, at: usize, volts: &[Complex]) -> Vec<(Cause, f64)> {
        let s = turning(hertz, true);
        // The current through each thing, squared, times its impedance: together they are the
        // impedance at the place, as no power gets lost on the way.
        let whole = volts[at];
        let mut shares: HashMap<Cause, f64> = HashMap::new();
        let mut add = |cause: Cause, value: Complex| {
            *shares.entry(cause).or_default() += (value / whole).re;
        };
        let is_capacitor = |i: usize| {
            let own = |l: &&(usize, Option<usize>, Link)| l.0 == i && l.1.is_none();
            let mut own = self.links.iter().filter(own);
            own.any(|l| matches!(l.2, Link::Series { farads, .. } if farads > 0.0))
        };
        let of_copper = |i: usize| match self.places[i].0 {
            AREA => Cause::Areas,
            part if i != at && is_capacitor(i) => Cause::Coil(part),
            part if i == at => Cause::Way(part),
            part => Cause::Feeds(part),
        };
        for (own, loops) in &self.coppers {
            let factor = copper_gives(loops, hertz, s);
            for (i, &a) in own.iter().enumerate() {
                for (j, &b) in own[..i].iter().enumerate() {
                    let growth = -loops.growth[i * loops.count + j];
                    if growth > 0.0 {
                        let over = volts[a] - volts[b];
                        let value = factor * (growth / 2.0).into() * over * over;
                        add(of_copper(a), value);
                        add(of_copper(b), value);
                    }
                }
            }
        }
        for &(a, plate) in &self.plates {
            add(Cause::Areas, plate_gives(plate, s) * volts[a] * volts[a]);
        }
        for &(a, b, link) in &self.links {
            let over = volts[a] - b.map_or(Complex::default(), |b| volts[b]);
            let amps = link.gives(s) * over;
            let part = self.places[a].0;
            match link {
                Link::Series { ohms, henries, farads } if farads > 0.0 => {
                    add(Cause::Resists(part), amps * amps * ohms.max(1e-5).into());
                    add(Cause::Coil(part), amps * amps * s * henries.into());
                    add(Cause::Small(part), amps * amps / (s * farads.into()));
                }
                _ => add(Cause::Feeds(part), amps * over),
            }
        }
        let mut out: Vec<(Cause, f64)> = shares.into_iter().collect();
        out.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()).then(a.0.cmp(&b.0)));
        out
    }
}

/// A current that goes up and down, for ever or only some times in a row.
pub(crate) fn turning(hertz: f64, fades: bool) -> Complex {
    let turn = TAU * hertz;
    Complex::new(if fades { FADES * turn } else { 0.0 }, turn)
}

fn plate_gives(plate: Plate, s: Complex) -> Complex {
    s * Complex::new(plate.farads, -plate.farads * plate.loss)
}

/// Copper resists as well, more so where currents only use its skin.
fn copper_gives(loops: &Loops, hertz: f64, s: Complex) -> Complex {
    let ohms = loops.ratio * (1.0 + hertz / SKIN).sqrt();
    Complex::from(1.0) / (s + ohms.into())
}

/// The sum of all products. In four rows at once, so that a processor can work on them together.
fn dot(a: &[Complex], b: &[Complex]) -> Complex {
    let size = a.len().min(b.len());
    let (a, b) = (&a[..size], &b[..size]);
    let (mut re, mut im) = ([0.0; 4], [0.0; 4]);
    let (a, b) = (a.chunks_exact(4), b.chunks_exact(4));
    let rest = a.remainder().iter().zip(b.remainder());
    let rest = rest.fold(Complex::default(), |sum, (a, b)| sum + *a * *b);
    for (a, b) in a.zip(b) {
        for k in 0..4 {
            re[k] += a[k].re * b[k].re - a[k].im * b[k].im;
            im[k] += a[k].re * b[k].im + a[k].im * b[k].re;
        }
    }
    Complex::new(re.iter().sum(), im.iter().sum()) + rest
}


#[cfg(test)]
mod tests {
    use super::*;
    use ecad_sim::Simulation;
    use ecad_spice::{Dialect, Netlist};

    /// A chip, two capacitors and a supply behind a bead, with copper between them, against the
    /// circuit simulator.
    #[test]
    fn same_as_the_simulator() {
        let mut web = Web::default();
        let [chip, near, far, before, after] = [0, 1, 2, 3, 4].map(|p| web.place(p, NetId(1)));
        let series = |ohms, henries, farads| Link::Series { ohms, henries, farads };
        web.links = vec![
            (near, None, series(0.02, 1e-9, 1e-7)),
            (far, None, series(0.004, 2e-9, 1e-5)),
            (before, Some(after), Link::Bead { ohms: 0.03, most: 600.0 }),
            (before, None, series(0.05, 1e-7, 0.0)),
        ];
        // Copper of 2 nH from the chip to the first capacitor, and 5 nH from there to the others.
        let mut growth = vec![0.0; 16];
        for (a, b, henries) in [(0, 1, 2e-9), (1, 2, 5e-9), (2, 3, 1e-9)] {
            for (i, j, sign) in [(a, a, 1.0), (b, b, 1.0), (a, b, -1.0), (b, a, -1.0)] {
                growth[i * 4 + j] += sign / henries;
            }
        }
        web.coppers = vec![(vec![chip, near, far, after], Loops { count: 4, growth, ratio: 0.0, plates: Vec::new() })];

        let bead = 600.0 / (TAU * 6e7);
        let text = format!(
            "test\nI1 0 chip AC 1\nL1 chip near 2n\nL2 near far 5n\nL3 far after 1n\n\
             C1 near a1 100n\nL4 a1 a2 1n\nR1 a2 0 0.02\nC2 far b1 10u\nL5 b1 b2 2n\nR2 b2 0 0.004\n\
             R3 after c 0.03\nL6 c before {bead:e}\nR4 c before 600\nL7 before d 100n\nR5 d 0 0.05\n\
             .ac dec 5 10k 100meg\n.end\n"
        );
        let netlist = Netlist::parse(&text, Dialect::LTSPICE_PSPICE).unwrap();
        let simulation = Simulation::new(&netlist).unwrap();
        let probes = ["chip", "far"].map(|n| simulation.voltage(n).unwrap());
        let analysis = &netlist.analyses().unwrap()[0];
        let results = simulation.run(analysis, &probes, &mut |_| true).unwrap();
        assert_eq!(results.axis.len(), 21);
        for (i, &hertz) in results.axis.iter().enumerate() {
            let own = &web.solve(hertz, false, &[chip], &[chip, far])[0];
            for (own, theirs) in own.iter().zip([0, 1].map(|p| results.complex(p)[i])) {
                let error = (*own - theirs).magnitude() / theirs.magnitude();
                assert!(error < 1e-3, "{hertz}: {own:?}, {theirs:?}");
            }
        }
    }

    /// Causes add up to all of the impedance, and name what it is: the first capacitor alone at the
    /// top, and the two that ring with each other in between.
    #[test]
    fn causes_of_an_impedance() {
        let mut web = Web::default();
        let [chip, near, far] = [0, 1, 2].map(|p| web.place(p, NetId(1)));
        let series = |ohms, henries, farads| Link::Series { ohms, henries, farads };
        web.links =
            vec![(near, None, series(0.02, 1e-9, 1e-7)), (far, None, series(0.004, 2e-9, 1e-5))];
        let mut growth = vec![0.0; 9];
        for (a, b, henries) in [(chip, near, 0.2e-9), (near, far, 5e-9)] {
            for (i, j, sign) in [(a, a, 1.0), (b, b, 1.0), (a, b, -1.0), (b, a, -1.0)] {
                growth[i * 3 + j] += sign / henries;
            }
        }
        let loops = Loops { count: 3, growth, ratio: 0.0, plates: Vec::new() };
        web.coppers = vec![(vec![chip, near, far], loops)];
        for hertz in [1e5, 5.5e6, 1e8] {
            let sum: f64 = web.causes(hertz, &[chip])[0].iter().map(|c| c.1).sum();
            assert!((sum - 1.0).abs() < 1e-6, "{sum}");
        }
        assert_eq!(web.causes(1e5, &[chip])[0][0].0, Cause::Small(2));
        assert_eq!(web.causes(1e8, &[chip])[0][0].0, Cause::Coil(1));
        // 100 nF and the coils of the way to the other one.
        let ringing: Vec<Cause> = web.causes(5.6e6, &[chip])[0][..2].iter().map(|c| c.0).collect();
        assert!(ringing.contains(&Cause::Small(1)) && ringing.contains(&Cause::Coil(2)), "{ringing:?}");
    }

    /// A coil and a capacitor without any loss would ring for ever.
    #[test]
    fn sharp_peaks() {
        let mut web = Web::default();
        let place = web.place(0, NetId(1));
        for (henries, farads) in [(1e-5, 0.0), (0.0, 1e-7)] {
            web.links.push((place, None, Link::Series { ohms: 1e-5, henries, farads }));
        }
        assert_eq!(web.brings(), [Brings::Steady]);
        let hertz = 1.0 / (TAU * (1e-5_f64 * 1e-7).sqrt());
        let ohms = web.solve(hertz, true, &[place], &[place])[0][0].magnitude();
        // 10 ohms is what one step makes of it, and 5 times that some steps in a row.
        assert!((ohms - 50.0).abs() < 1.0, "{ohms}");
    }
}
