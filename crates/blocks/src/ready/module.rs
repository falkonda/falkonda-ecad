//! Supplies out of finished converters with three pins.

use super::Ready;
use super::chips::{MODULES, Module};
use super::draw::Drawing;
use super::supply::{Supply, range};
use super::values::{rating, text};
use ecad_schematic::Shape;

/// Up to here they give their full current, by the curves in their datasheets.
const WARMEST: f64 = 70.0;

fn find(ask: &Supply, amps: impl Fn(&Module) -> Option<f64>) -> Result<&'static Module, String> {
    let Supply { input: (low, high), output, current, ambient, .. } = *ask;
    let known: Vec<&Module> = MODULES.iter().filter(|m| amps(m).is_some()).collect();
    let fits: Vec<&Module> =
        known.iter().copied().filter(|m| (m.volts - output).abs() < 1e-6).collect();
    if fits.is_empty() {
        let mut volts: Vec<f64> = known.iter().map(|m| m.volts).collect();
        volts.sort_by(f64::total_cmp);
        volts.dedup();
        let volts: Vec<String> = volts.iter().map(f64::to_string).collect();
        return Err(format!("modules are made for {} V", volts.join(", ")));
    }
    if ambient > WARMEST {
        return Err(format!("modules give their full current up to {WARMEST} °C"));
    }
    let most = fits.iter().filter_map(|m| amps(m)).fold(0.0, f64::max);
    if current > most + 1e-9 {
        return Err(format!("it gives {} at most", text(most, "A")));
    }
    let strong = fits.iter().filter(|m| amps(m).is_some_and(|a| current <= a + 1e-9));
    let strong: Vec<&&Module> = strong.collect();
    let found = strong.iter().find(|m| m.input.0 <= low && high <= m.input.1);
    found.map(|m| **m).ok_or_else(|| {
        let widest = strong.iter().map(|m| m.input).fold((f64::MAX, 0.0), |a: (f64, f64), b| {
            (a.0.min(b.0), a.1.max(b.1))
        });
        format!("its input must be {}", range(widest))
    })
}

fn chip_name(symbol: &str) -> String {
    symbol.split_once(':').map_or(symbol, |(_, name)| name).to_owned()
}

/// `10uF 50V X7R` for a side with this voltage, with its package.
fn capacitor(volts: f64) -> Result<(String, &'static str), String> {
    let rated = rating((1.5 * volts).max(16.0)).ok_or("no capacitor is rated for this")?;
    let package = match rated > 16.0 {
        true => "Capacitor_SMD:C_1206_3216Metric",
        false => "Capacitor_SMD:C_0805_2012Metric",
    };
    Ok((format!("10uF {rated}V X7R"), package))
}

fn heat() -> String {
    format!("It gives its full current in air of up to {WARMEST} °C, and less above.")
}

pub fn positive(ask: Supply) -> Result<Ready, String> {
    let m = find(&ask, |m| Some(m.amps))?;
    let Supply { input, output, current, .. } = ask;
    let mut d = Drawing::default();
    d.wire(&[(28, 30), (54, 30)]);
    d.wire(&[(66, 30), (92, 30)]);
    let why = "the datasheet leaves it to you: 10 uF makes the ripple smaller";
    for (x, volts, role) in [(38, input.1, "Input capacitor"), (76, output, "Output capacitor")] {
        let (value, package) = capacitor(volts)?;
        d.grounded("Device:C", (x, 30), value, package, role, why.into());
    }
    d.part(
        m.symbol,
        (60, 30),
        chip_name(m.symbol),
        "",
        "Converter",
        format!("a finished module with its coil inside, up to {} ({})", text(m.amps, "A"), m.source),
    );
    d.ground((60, 36));
    d.ground_flag = vec![(38, 37), (32, 37)];
    d.ports.push(("VIN", Shape::Input, (28, 30), false));
    d.ports.push(("VOUT", Shape::Output, (92, 30), true));
    let off = m.accuracy * output;
    let summary = format!(
        "{output} V ({:.2} to {:.2} V), {} from {}, a finished module",
        output - off,
        output + off,
        text(current, "A"),
        range(input)
    );
    Ok(Ready::new(format!("{output} V module supply"), summary, vec![heat()], d, (28, 48)))
}

/// The output of the module is tied to ground, so that its ground pin goes below.
pub fn below_ground(ask: Supply) -> Result<Ready, String> {
    let m = find(&ask, |m| m.below)?;
    let Supply { input, output, current, .. } = ask;
    let most = m.below.unwrap_or_default();
    let mut d = Drawing::default();
    d.wire(&[(28, 30), (54, 30)]);
    d.wire(&[(66, 30), (72, 30), (72, 32)]);
    d.ground((72, 32));
    d.wire(&[(60, 36), (60, 44), (100, 44)]);
    let why = "the value of the datasheet for a negative output";
    for (at, volts, role) in
        [((38, 30), input.1, "Input capacitor"), ((76, 44), output, "Output capacitor")]
    {
        let (value, package) = capacitor(volts)?;
        d.grounded("Device:C", at, value, package, role, why.into());
    }
    d.part(
        m.symbol,
        (60, 30),
        chip_name(m.symbol),
        "",
        "Converter",
        format!(
            "a finished module, up to {} this way. Its output is tied to ground, so its ground pin \
             goes to -{output} V ({})",
            text(most, "A"),
            m.source
        ),
    );
    d.flag((90, 44));
    d.at_ground = Some(m.symbol);
    d.ports.push(("VIN", Shape::Input, (28, 30), false));
    d.ports.push(("VOUT", Shape::Output, (100, 44), true));
    let mut check = vec![
        heat(),
        "Its ground pin is not at ground here: keep it apart from the ground of the board.".into(),
    ];
    if input.1 + output > m.input.1 {
        check.push(format!(
            "{:.0} V are across the module at the highest input. Its datasheet allows this input, \
             but it bears {} V as a positive supply: ask its maker.",
            input.1 + output,
            m.input.1
        ));
    }
    let off = m.accuracy * output;
    let summary = format!(
        "-{output} V (-{:.2} to -{:.2} V), {} from {}, a finished module",
        output - off,
        output + off,
        text(current, "A"),
        range(input)
    );
    Ok(Ready::new(format!("-{output} V module supply"), summary, check, d, (28, 60)))
}
