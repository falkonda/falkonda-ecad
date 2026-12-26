//! Supplies with little noise: linear regulators for what measures, plays or receives.

use super::Ready;
use super::chips::{PUMP, QUIET, QUIET_NEGATIVE, Quiet};
use super::draw::{At, Drawing};
use super::split::{SMALL, Split};
use super::supply::{HOTTEST, Supply, range};
use super::values::{divider, rating, text};
use ecad_schematic::Shape;

/// What a regulator does in a supply.
struct Work {
    split: Option<Split>,
    /// The lowest and the highest output.
    bounds: (f64, f64),
    needs: f64,
    heat: f64,
    hot: f64,
    noise: f64,
}

/// Works with voltages without their signs.
fn work(chip: &Quiet, ask: &Supply) -> Result<Work, String> {
    let Supply { input: (low, high), output, current, ambient, .. } = *ask;
    let usual = chip.feedback.1;
    if output < usual - 1e-6 {
        return Err(format!("a quiet regulator gives {usual} V or more"));
    }
    if high > chip.input.1 {
        return Err(format!(
            "a quiet regulator bears {} V: first make about {:.1} V with a switching supply, then \
             this out of it",
            chip.input.1,
            before(chip, output)
        ));
    }
    if current > chip.amps + 1e-9 {
        return Err(format!("a quiet regulator gives {} at most", text(chip.amps, "A")));
    }
    // At its lowest voltage it is one wire instead of two resistors.
    let split = (output > 1.004 * usual).then(|| {
        let (upper, lower) = divider(output / usual - 1.0, chip.lower);
        Split { upper, lower, feedback: chip.feedback }
    });
    let bounds = split.map_or((chip.feedback.0, chip.feedback.2), |s| s.bounds());
    let needs = needs(chip, output, bounds.1);
    if low < needs - 1e-9 {
        return Err(format!("a quiet regulator needs {needs:.2} V at its input for this"));
    }
    let heat = (high - bounds.0) * current;
    let hot = ambient + heat * chip.thermal;
    if hot > HOTTEST {
        return Err(format!(
            "a quiet regulator would turn {} into heat and reach {hot:.0} °C: first make about \
             {:.1} V with a switching supply, then this out of it",
            text(heat, "W"),
            before(chip, output)
        ));
    }
    let noise = chip.noise.iter().find(|n| output <= n.0 + 1e-6).or(chip.noise.last());
    let noise = noise.map_or(0.0, |n| n.1);
    Ok(Work { split, bounds, needs, heat, hot, noise })
}

fn needs(chip: &Quiet, output: f64, highest: f64) -> f64 {
    let lost = chip.dropout.iter().rev().find(|d| output >= d.0 - 1e-6).map_or(0.0, |d| d.1);
    (highest + lost).max(chip.input.0)
}

/// What a supply before it should give: enough, but not much more, as that would only be heat.
fn before(chip: &Quiet, output: f64) -> f64 {
    ((needs(chip, output, 1.03 * output) * 1.05) * 10.0).ceil() / 10.0
}

fn capacitor(d: &mut Drawing, at: At, volts: f64, role: &'static str) -> Result<(), String> {
    let rated = rating((2.0 * volts).max(10.0)).or(rating(1.5 * volts));
    let rated = rated.ok_or("no capacitor is rated for this input")?;
    let package = match rated > 16.0 {
        true => "Capacitor_SMD:C_0805_2012Metric",
        false => SMALL,
    };
    let why = "the value of the datasheet, which wants 1.5 uF or more of it left at this voltage; \
               rated higher, as ceramic capacitors lose value near their limit";
    let value = format!("2.2uF {rated}V X7R");
    d.grounded("Device:C", at, value, package, role, why.into());
    Ok(())
}

/// Draws a regulator at `(x, 30)`. Its input is a wire at the height of 20, and its output one at
/// 28, both of which this makes.
fn draw(
    d: &mut Drawing,
    x: i32,
    from: i32,
    chip: &Quiet,
    ask: &Supply,
    w: &Work,
) -> Result<(), String> {
    d.wire(&[(from, 20), (x, 20), (x, 22)]);
    d.wire(&[(x - 10, 28), (x - 14, 28), (x - 14, 20)]);
    d.wire(&[(x + 10, 28), (x + 50, 28)]);
    capacitor(d, (x - 30, 20), ask.input.1, "Input capacitor")?;
    regulator(d, x, chip, w, ask);
    capacitor(d, (x + 36, 28), ask.output, "Output capacitor")?;
    match w.split {
        Some(split) => {
            d.wire(&[(x - 10, 30), (x - 12, 30), (x - 12, 43), (x + 16, 43)]);
            d.wire(&[(x + 16, 43), (x + 16, 37), (x + 20, 37)]);
            let why = format!("near the {} of the datasheet", text(chip.lower, ""));
            split.draw(d, (x + 20, 28), why);
        }
        None => d.wire(&[(x - 10, 30), (x - 12, 30), (x - 12, 43), (x + 16, 43), (x + 16, 28)]),
    }
    Ok(())
}

fn regulator(d: &mut Drawing, x: i32, chip: &Quiet, w: &Work, ask: &Supply) {
    d.part(
        chip.symbol,
        (x, 30),
        chip.value.into(),
        "",
        "Regulator",
        format!(
            "about {} of noise from 10 Hz to 100 kHz; up to {} of heat, so {:.0} °C in air of {} \
             °C; needs {:.2} V or more at its input ({})",
            text(w.noise, "V"),
            text(w.heat, "W"),
            w.hot,
            ask.ambient,
            w.needs,
            chip.source
        ),
    );
    d.ground((x, 36));
}

fn check(chip: &Quiet) -> Vec<String> {
    vec![
        format!(
            "The heat is worked out with {} K/W, the value of the datasheet. Copper at the ground \
             pin helps.",
            chip.thermal
        ),
        "Keep the wire to the feedback pin short and away from switching supplies: it picks up \
         noise."
            .into(),
    ]
}

fn summary(sign: &str, ask: &Supply, w: &Work, from: &str) -> String {
    format!(
        "{sign}{} V ({sign}{:.2} to {sign}{:.2} V), {} from {from}, quiet: about {} of noise",
        ask.output,
        w.bounds.0,
        w.bounds.1,
        text(ask.current, "A"),
        text(w.noise, "V")
    )
}

fn alone(chip: &Quiet, ask: Supply, sign: &str) -> Result<Ready, String> {
    let w = work(chip, &ask)?;
    let mut d = Drawing::default();
    draw(&mut d, 60, 18, chip, &ask, &w)?;
    d.ground_flag = vec![(30, 27), (24, 27)];
    d.ports.push(("VIN", Shape::Input, (18, 20), false));
    d.ports.push(("VOUT", Shape::Output, (110, 28), true));
    let input = match sign {
        "" => range(ask.input),
        _ => range((-ask.input.0, -ask.input.1)),
    };
    let summary = summary(sign, &ask, &w, &input);
    let output = if sign.is_empty() { ask.output } else { -ask.output };
    Ok(Ready::new(format!("{output} V quiet supply"), summary, check(chip), d, (18, 54)))
}

pub fn positive(ask: Supply) -> Result<Ready, String> {
    alone(&QUIET, ask, "")
}

/// Out of a negative input. All voltages come without their signs.
pub fn negative(ask: Supply) -> Result<Ready, String> {
    if ask.input.0 <= ask.output {
        return Err(format!(
            "the input can be -{} V, which is not further below ground than -{} V",
            ask.input.0, ask.output
        ));
    }
    alone(&QUIET_NEGATIVE, ask, "-")
}

/// The input is turned over by a small chip without a coil, and then made even.
pub fn below_ground(ask: Supply) -> Result<Ready, String> {
    let Supply { input: (low, high), output, current, ambient, .. } = ask;
    if low < PUMP.input.0 || high > PUMP.input.1 {
        return Err(format!("its input must be {}", range(PUMP.input)));
    }
    if current > PUMP.amps + 1e-9 {
        return Err(format!("it gives {} at most", text(PUMP.amps, "A")));
    }
    // Its resistance is given for 25 °C, and switches have about 1.4 times as much when hot.
    let lost = 1.4 * PUMP.ohms * current;
    let hot = ambient + lost * current * PUMP.thermal;
    if hot > HOTTEST {
        return Err(format!("it would reach {hot:.0} °C"));
    }
    let raw = (low - lost - PUMP.ripple * current / PUMP.amps / 2.0, high);
    let w = work(&QUIET_NEGATIVE, &Supply { input: raw, ..ask }).map_err(|why| {
        format!("{why}; from {low} V only {:.1} V below ground are left at this current", raw.0)
    })?;

    let mut d = Drawing::default();
    d.wire(&[(-8, 16), (46, 16), (46, 30), (50, 30)]);
    let (value, package) = tank(high)?;
    let why = "the value of the datasheet";
    d.grounded("Device:C", (2, 16), value.clone(), package, "Input capacitor", why.into());
    let rated = rating(1.5 * high).ok_or("no capacitor is rated for this input")?.max(16.0);
    let fast = format!("100nF {rated}V X7R");
    let why_fast = "takes the fast part of the current, close to the chip";
    d.grounded("Device:C", (18, 16), fast, SMALL, "Input capacitor", why_fast.into());
    let (most, on) = PUMP.enable;
    if high <= most {
        d.wire(&[(50, 28), (46, 28)]);
    } else {
        // Its own resistor to ground, 600k, is much larger than these.
        let (upper, lower) = divider(high / most - 1.0, 10e3);
        let at_low = low * lower / (upper + lower);
        if at_low < 1.1 * on {
            return Err(format!(
                "from {high} V down to {low} V is too wide for what switches the chip on"
            ));
        }
        d.part(
            "Device:R",
            (34, 19),
            format!("{} 1%", text(upper, "")),
            super::split::RESISTOR,
            "Resistor at the enable pin",
            format!("the pin bears {most} V only; it gets {at_low:.1} V at the lowest input"),
        );
        d.wire(&[(34, 22), (34, 28), (50, 28)]);
        let role = "Resistor at the enable pin";
        let why = "the other one of the two".into();
        let value = format!("{} 1%", text(lower, ""));
        d.grounded("Device:R", (34, 28), value, super::split::RESISTOR, role, why);
    }
    d.part(
        PUMP.symbol,
        (60, 30),
        PUMP.value.into(),
        "",
        "Inverter",
        format!(
            "turns the input over with a capacitor instead of a coil; loses up to {lost:.1} V at \
             {} ({})",
            text(current, "A"),
            PUMP.source
        ),
    );
    d.ground((58, 38));
    d.crosses.push((70, 34));
    d.wire(&[(70, 30), (84, 30)]);
    d.wire(&[(70, 32), (76, 32), (76, 36), (84, 36)]);
    let why = "carries the charge below ground, the value of the datasheet";
    d.part("Device:C", (84, 33), value.clone(), package, "Flying capacitor", why.into());
    d.wire(&[(70, 26), (74, 26), (74, 20), (100, 20)]);
    let why = "the value of the datasheet; between the two chips";
    d.grounded("Device:C", (100, 20), value, package, "Middle capacitor", why.into());
    d.flag((108, 20));
    draw(&mut d, 146, 100, &QUIET_NEGATIVE, &Supply { input: raw, ..ask }, &w)?;
    d.ground_flag = vec![(2, 23), (-4, 23)];
    d.ports.push(("VIN", Shape::Input, (-8, 16), false));
    d.ports.push(("VOUT", Shape::Output, (196, 28), true));
    d.shift((16, 0));
    let mut check = check(&QUIET_NEGATIVE);
    check.push(format!(
        "The inverter switches at about 120 kHz. Its resistance is {} ohm at 25 °C; 1.4 times that \
         is reckoned with here for a hot chip, which the datasheet does not say.",
        PUMP.ohms
    ));
    let summary = summary("-", &ask, &w, &range(ask.input));
    Ok(Ready::new(format!("-{output} V quiet supply"), summary, check, d, (8, 56)))
}

/// The three large capacitors of the inverter.
fn tank(volts: f64) -> Result<(String, &'static str), String> {
    let rated = rating((1.5 * volts).max(10.0)).ok_or("no capacitor is rated for this input")?;
    let package = match rated > 16.0 {
        true => "Capacitor_SMD:C_1206_3216Metric",
        false => "Capacitor_SMD:C_0805_2012Metric",
    };
    Ok((format!("10uF {rated}V X7R"), package))
}
