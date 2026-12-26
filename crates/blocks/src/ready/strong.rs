//! Switching supplies for more current, each with the circuit of its datasheet.

use super::Ready;
use super::chips::{ISL8026, ISL85003, Strong};
use super::draw::{At, Drawing, Turned};
use super::split::{RESISTOR, SMALL, Split};
use super::supply::{HOTTEST, Supply, name, range};
use super::values::{E6, E24, divider, nearest, rating, text};
use ecad_schematic::Shape;
use std::f64::consts::PI;

const C0805: &str = "Capacitor_SMD:C_0805_2012Metric";
const C1206: &str = "Capacitor_SMD:C_1206_3216Metric";
const C1210: &str = "Capacitor_SMD:C_1210_3225Metric";

/// What a supply does at its limits.
struct Work {
    ask: Supply,
    /// The shortest time that the upper switch is on.
    on: f64,
    needs: f64,
    henries: f64,
    ripple: f64,
    peak: f64,
    /// Lost in the switches alone, and how hot that makes the chip.
    lost: f64,
    hot: f64,
    split: Split,
}

/// Coils that all makers have, up to 47 uH.
const COILS: [f64; 13] = [
    0.47e-6, 0.68e-6, 1e-6, 1.5e-6, 2.2e-6, 3.3e-6, 4.7e-6, 6.8e-6, 10e-6, 15e-6, 22e-6, 33e-6,
    47e-6,
];

/// Output, least and most coil, and capacitors at the output, from the tables of the datasheets.
type Line = (f64, f64, f64, &'static [f64]);

const FOR_ISL8026: &[Line] = &[
    (0.8, 0.47e-6, 1e-6, &[22e-6; 4]),
    (1.5, 0.47e-6, 1e-6, &[22e-6; 2]),
    (2.5, 0.68e-6, 1.5e-6, &[22e-6; 2]),
    (3.6, 1e-6, 2.2e-6, &[22e-6; 2]),
];

/// The table has one coil for each at 12 V. At 18 V a larger one keeps the ripple as small.
const FOR_ISL85003: &[Line] = &[
    (0.8, 1.8e-6, 2.2e-6, &[22e-6, 22e-6]),
    (1.2, 2.2e-6, 3.3e-6, &[22e-6, 22e-6]),
    (2.5, 3.3e-6, 4.7e-6, &[47e-6, 22e-6]),
    (5.0, 4.7e-6, 6.8e-6, &[47e-6, 22e-6]),
];

pub fn strong(chip: &Strong, ask: Supply) -> Result<Ready, String> {
    let Supply { input: (low, high), output, current, ambient, .. } = ask;
    if low < chip.input.0 || high > chip.input.1 {
        return Err(format!("its input must be {}", range(chip.input)));
    }
    if current > chip.amps + 1e-9 {
        return Err(format!("it gives {} at most", text(chip.amps, "A")));
    }
    if output < chip.output.0 - 1e-6 || output > chip.output.1 + 1e-6 {
        return Err(format!("it is known here for {} only", range(chip.output)));
    }
    let share = output / high;
    let on = share / chip.hertz;
    // Where the datasheet is silent, as much as others need is kept.
    let shortest = chip.on_time.unwrap_or(150e-9);
    if on < shortest {
        return Err(format!(
            "from {high} V its switch would have to be on for {:.0} ns only, and it cannot do less \
             than {:.0} ns",
            on * 1e9,
            shortest * 1e9
        ));
    }
    let needs = output / chip.most_on + current * (chip.switches.0 + 0.05);
    if low < needs {
        return Err(format!("it needs about {needs:.2} V at its input for this current"));
    }
    let squares = |share: f64| {
        let (upper, lower) = chip.switches;
        current * current * (upper * share + lower.unwrap_or(0.0) * (1.0 - share))
    };
    let lost = squares(share).max(squares(output / low));
    let hot = ambient + lost * chip.thermal;
    if hot > HOTTEST {
        return Err(format!(
            "its switches would turn {} into heat and reach {hot:.0} °C",
            text(lost, "W")
        ));
    }

    let table = match chip.symbol {
        s if s == ISL8026.symbol => FOR_ISL8026,
        s if s == ISL85003.symbol => FOR_ISL85003,
        _ => &[],
    };
    let line = table.iter().find(|l| output <= l.0 + 1e-6);
    let ripple = |henries: f64| output * (high - output) / (high * henries * chip.hertz);
    // The datasheets want about 30% of the current. Small currents would need huge coils.
    let wanted = match line {
        Some(_) => 0.3 * chip.amps,
        None => 0.3 * current.max(0.4 * chip.amps),
    };
    let (least, largest) = line.map_or((0.0, 47e-6), |l| (l.1, l.2));
    let mut usable =
        COILS.into_iter().filter(|l| (least * 0.99..=largest * 1.01).contains(l)).peekable();
    let last = COILS.into_iter().rev().find(|l| *l <= largest * 1.01).unwrap_or(COILS[0]);
    let henries = usable.find(|l| ripple(*l) <= wanted * 1.05).unwrap_or(last);
    let ripple = ripple(henries);
    let peak = current + ripple / 2.0;
    if peak > chip.peak {
        return Err(format!(
            "the current in its coil would reach {peak:.1} A, and it may stop at {} A",
            chip.peak
        ));
    }
    let ratio = output / chip.feedback.1 - 1.0;
    let near = match chip.symbol {
        s if s == ISL8026.symbol => 100e3,
        // Its upper one belongs to what keeps it stable.
        s if s == ISL85003.symbol && ratio > 0.01 => 301e3 / ratio,
        _ => 10e3,
    };
    let split = (ratio > 0.01).then(|| divider(ratio, near));
    let (upper, lower) = split.ok_or_else(|| {
        format!("it is known here for more than {} V only", chip.feedback.1)
    })?;
    let split = Split { upper, lower, feedback: chip.feedback };
    let w = Work { ask, on, needs, henries, ripple, peak, lost, hot, split };

    let mut d = Drawing::default();
    let bottom = match line {
        Some(line) if chip.symbol == ISL8026.symbol => isl8026(&mut d, &w, line.3)?,
        Some(line) => isl85003(&mut d, &w, line.3)?,
        None => sgm61450(&mut d, &w)?,
    };
    let bounds = w.split.bounds();
    let summary = format!(
        "{output} V ({:.2} to {:.2} V), {} from {}, switching",
        bounds.0,
        bounds.1,
        text(current, "A"),
        range(ask.input)
    );
    Ok(Ready::new(name(output), summary, check(chip, &w), d, (8, bottom)))
}

fn check(chip: &Strong, w: &Work) -> Vec<String> {
    let Supply { input: (low, high), output, current, ambient, .. } = w.ask;
    let mut out = vec![
        format!(
            "Inductor: choose one for {:.1} A or more all the time that does not saturate at \
             {:.2} A, with less than 30 mohm, and take its footprint. The one here is only a usual \
             size.",
            1.2 * current,
            w.peak
        ),
        format!(
            "Heat: the switches alone lose up to {} and bring the chip to {:.0} °C, on a board \
             like that of its maker. Switching itself adds to that: the chip may lose {} in all, \
             so look at the curves in the datasheet.",
            text(w.lost, "W"),
            w.hot,
            text((HOTTEST - ambient) / chip.thermal, "W")
        ),
        "Put the metal below the chip on a large ground area with many vias, the input capacitors \
         right at the chip, and keep the wire to the inductor short."
            .to_owned(),
    ];
    match chip.on_time {
        None => out.push(format!(
            "The datasheet does not say how short its switch can be on. Here it is {:.0} ns at \
             {high} V.",
            w.on * 1e9
        )),
        Some(shortest) if w.on < 1.25 * shortest => out.push(format!(
            "At {high} V the switch is on for {:.0} ns, close to its shortest time of {:.0} ns.",
            w.on * 1e9,
            shortest * 1e9
        )),
        Some(_) => {}
    }
    if low < w.needs + 0.3 {
        out.push(format!(
            "The lowest input is close to the {:.2} V that it needs at this current.",
            w.needs
        ));
    }
    if output > 5.0 && chip.switches.1.is_none() || output < 1.0 {
        out.push("Try how it answers to jumps of the load: the values are worked out.".to_owned());
    }
    out
}

/// A usual size of coil for this current.
fn coil_size(amps: f64) -> &'static str {
    match amps {
        a if a <= 3.0 => "Inductor_SMD:L_Coilcraft_XAL4030-XXX",
        a if a <= 5.0 => "Inductor_SMD:L_Coilcraft_XAL5030-XXX",
        _ => "Inductor_SMD:L_Coilcraft_XAL6060-XXX",
    }
}

fn coil(d: &mut Drawing, (x, y): At, w: &Work) {
    let why = format!(
        "ripple {} at {} V, and {:.2} A at the peak",
        text(w.ripple, "A"),
        w.ask.input.1,
        w.peak
    );
    let value = text(w.henries, "H");
    d.part("Device:L", (x, y), value, coil_size(w.peak), "Inductor", why);
    d.turn_last(Turned::Left);
}

/// The capacitors at the output from `x` on, and its end.
fn output(d: &mut Drawing, (x, y): At, from: i32, all: &[f64], w: &Work, why: &str) {
    let volts = w.ask.output;
    let rated = rating((2.0 * volts).max(10.0)).or(rating(1.5 * volts)).unwrap_or(50.0);
    let step = 16;
    for (farads, x) in all.iter().zip((x..).step_by(step)) {
        let package = match (farads * 1e6).round() as i32 {
            ..=22 if rated <= 10.0 => C0805,
            ..=22 if rated <= 25.0 => C1206,
            47 if rated <= 10.0 => C1206,
            _ => C1210,
        };
        let value = format!("{} {rated}V X5R", text(*farads, "F"));
        d.grounded("Device:C", (x, y), value, package, "Output capacitor", why.into());
    }
    let last = x + (step * (all.len() - 1)) as i32;
    d.wire(&[(from, y), (last + 18, y)]);
    d.flag((last + 10, y));
    d.ports.push(("VOUT", Shape::Output, (last + 18, y), true));
}

fn input(d: &mut Drawing, places: &[i32], farads: f64, w: &Work, why: &str) -> Result<(), String> {
    let high = w.ask.input.1;
    // Large capacitors for more than 50 V are rare. The datasheet takes 50 V for up to 42 V.
    let spare = if high > 24.0 { 1.15 } else { 1.5 };
    let rated = rating((spare * high).max(10.0));
    let rated = rated.ok_or("no capacitor is rated for this input")?;
    let package = match rated {
        r if r <= 10.0 => C0805,
        r if r <= 35.0 => C1206,
        _ => C1210,
    };
    let value = format!("{} {rated}V X7R", text(farads, "F"));
    for x in places {
        d.grounded("Device:C", (*x, 18), value.clone(), package, "Input capacitor", why.into());
    }
    let x = places[0];
    d.ground_flag = vec![(x, 25), (x - 6, 25)];
    Ok(())
}

fn regulator(d: &mut Drawing, chip: &Strong, x: i32, more: &str) {
    d.part(
        chip.symbol,
        (x, 30),
        chip.value.into(),
        "",
        "Regulator",
        format!("{}, up to {}{more} ({})", text(chip.hertz, "Hz"), text(chip.amps, "A"), chip.source),
    );
}

const TABLE: &str = "from the table of the datasheet";

fn isl8026(d: &mut Drawing, w: &Work, capacitors: &[f64]) -> Result<i32, String> {
    d.wire(&[(4, 18), (60, 18), (60, 20)]);
    d.ports.push(("VIN", Shape::Input, (4, 18), false));
    input(d, &[10, 26], 22e-6, w, TABLE)?;
    // All of these are at the input: on, even switching, 1 MHz, its own values that keep it
    // stable, and a soft start of 1 ms.
    d.wire(&[(44, 18), (44, 36), (48, 36)]);
    for y in [24, 28, 30, 32] {
        d.wire(&[(48, y), (44, y)]);
    }
    let more = "; the pins at its left choose its own settings: even switching, a start of 1 ms";
    regulator(d, &ISL8026, 60, more);
    d.wire(&[(58, 40), (58, 42), (60, 42), (60, 40)]);
    d.ground((60, 42));
    d.crosses.push((72, 24));
    d.wire(&[(72, 34), (74, 34), (74, 30)]);
    d.wire(&[(72, 32), (74, 32)]);
    d.wire(&[(72, 30), (80, 30)]);
    coil(d, (83, 30), w);
    d.wire(&[(72, 26), (77, 26), (77, 39), (92, 39)]);
    let why = "the 100k of the datasheet, or near it".to_owned();
    w.split.draw(d, (92, 30), why);
    Split::forward(d, (106, 30), 92, 22e-12);
    output(d, (123, 30), 86, capacitors, w, TABLE);
    d.shift((4, 0));
    Ok(58)
}

fn isl85003(d: &mut Drawing, w: &Work, capacitors: &[f64]) -> Result<i32, String> {
    d.wire(&[(4, 18), (58, 18), (58, 20)]);
    d.ports.push(("VIN", Shape::Input, (4, 18), false));
    input(d, &[8, 24], 10e-6, w, TABLE)?;
    d.wire(&[(48, 26), (44, 26), (44, 18)]);
    d.wire(&[(60, 20), (60, 10), (86, 10)]);
    let why = "for the 5 V that the chip makes for itself, the value of the datasheet";
    let role = "Capacitor of its own supply";
    d.grounded("Device:C", (86, 10), "1uF 10V X7R".into(), SMALL, role, why.into());
    d.flag((74, 10));
    // Even switching at any load.
    d.wire(&[(48, 28), (40, 28), (40, 10), (60, 10)]);
    let more = "; COMP at ground and SYNC at VDD choose its own settings and even switching";
    regulator(d, &ISL85003, 60, more);
    d.ground((60, 38));
    d.wire(&[(48, 30), (46, 30), (46, 51), (57, 51)]);
    d.wire(&[(63, 51), (77, 51), (77, 32)]);
    let why = "drives the upper switch, the value of the datasheet";
    d.part("Device:C", (60, 51), "100nF 16V X7R".into(), SMALL, "Boost capacitor", why.into());
    d.turn_last(Turned::Left);
    d.crosses.push((72, 24));
    d.wire(&[(72, 30), (74, 30)]);
    d.ground_aside((74, 30));
    d.wire(&[(72, 34), (74, 34), (74, 32)]);
    d.wire(&[(72, 32), (84, 32)]);
    coil(d, (87, 32), w);
    d.wire(&[(72, 26), (80, 26), (80, 41), (96, 41)]);
    let why = "the upper one is near the 301k that the datasheet always takes".to_owned();
    w.split.draw(d, (96, 32), why);
    let mut first = 112;
    if w.ask.output > 1.2 + 1e-6 {
        Split::forward(d, (111, 32), 96, 4.7e-12);
        first = 129;
    }
    output(d, (first, 32), 90, capacitors, w, TABLE);
    d.shift((4, 6));
    Ok(64)
}

/// The formulas of the datasheet of the SGM61450, for what keeps it stable.
struct Loop {
    ohms: f64,
    farads: f64,
    second: f64,
}

/// `farads` is what the output capacitors have left at their voltage, and `ohms` their resistance.
fn stable(volts: f64, amps: f64, farads: f64, ohms: f64, hertz: f64) -> Loop {
    let (gm, gmps, reference) = (407e-6, 14.0, 0.8);
    let pole = amps / (2.0 * PI * volts * farads);
    let zero = 1.0 / (2.0 * PI * ohms * farads);
    let cross = ((pole * zero).sqrt() * (pole * hertz / 2.0).sqrt()).sqrt();
    let r = 2.0 * PI * cross * farads * volts / (gm * reference * gmps);
    Loop {
        ohms: r,
        farads: volts * farads / (amps * r),
        second: (farads * ohms / r).max(1.0 / (r * hertz * PI)),
    }
}

fn sgm61450(d: &mut Drawing, w: &Work) -> Result<i32, String> {
    let chip = &super::chips::SGM61450;
    let Supply { input: (_, high), output: volts, current, .. } = w.ask;
    d.wire(&[(4, 18), (80, 18), (80, 22)]);
    d.ports.push(("VIN", Shape::Input, (4, 18), false));
    input(d, &[8, 24], 10e-6, w, "together about the 19 uF of the example in the datasheet")?;
    let why = "takes the fast part of the current, close to the chip";
    let fast = "220nF 50V X7R".to_owned();
    d.grounded("Device:C", (40, 18), fast, SMALL, "Input capacitor", why.into());
    regulator(d, chip, 80, "; it switches on by itself");
    d.ground((80, 36));
    d.crosses.push((70, 26));
    d.wire(&[(70, 28), (52, 28)]);
    let why = format!("sets {}", text(chip.hertz, "Hz"));
    d.grounded("Device:R", (52, 28), "243k 1%".into(), RESISTOR, "Resistor of the clock", why);

    let sw = 51;
    d.wire(&[(70, 30), (66, 30), (66, sw), (106, sw)]);
    d.wire(&[(90, 32), (94, 32)]);
    let why = "drives the switch, the value of the datasheet";
    let boost = "100nF 16V X7R".to_owned();
    d.part("Device:C", (94, 35), boost, SMALL, "Boost capacitor", why.into());
    d.wire(&[(94, 38), (94, sw)]);
    let bears = [40.0, 60.0].into_iter().find(|v| *v >= 1.3 * high).unwrap_or(60.0);
    let share = 1.0 - volts / high;
    let why = format!(
        "carries the current while the switch is off, {} on average, and gets warm: about {} at \
         0.5 V",
        text(current * share, "A"),
        text(0.5 * current * share, "W")
    );
    let value = format!("{bears}V 5A Schottky");
    d.part("Device:D_Schottky", (100, sw + 3), value, "Diode_SMD:D_SMC", "Diode", why);
    d.turn_last(Turned::Right);
    d.wire(&[(100, sw + 6), (100, sw + 8)]);
    d.ground((100, sw + 8));
    coil(d, (109, sw), w);

    // Capacitors lose more of their value the closer they are to their limit.
    let (capacitors, left): (&[f64], f64) = match volts {
        v if v <= 3.6 => (&[100e-6; 2], 0.65),
        v if v <= 5.5 => (&[100e-6; 2], 0.5),
        v if v <= 12.5 => (&[47e-6; 2], 0.4),
        _ => (&[22e-6; 2], 0.45),
    };
    let farads = left * capacitors.iter().sum::<f64>();
    let l = stable(volts, current, farads, 2e-3, chip.hertz);
    let why = "keeps it stable, by the formulas of the datasheet";
    d.wire(&[(90, 28), (128, 28)]);
    let value = format!("{} 1%", text(nearest(l.ohms, &E24), ""));
    d.part("Device:R", (112, 31), value, RESISTOR, "Resistor of the loop", why.into());
    let value = format!("{} 50V X7R", text(nearest(l.farads, &E6), "F"));
    d.grounded("Device:C", (112, 34), value, SMALL, "Capacitor of the loop", why.into());
    let value = format!("{} 50V C0G", text(nearest(l.second, &E6), "F"));
    d.grounded("Device:C", (128, 28), value, SMALL, "Capacitor of the loop", why.into());

    d.wire(&[(90, 26), (144, 26), (144, sw + 9), (148, sw + 9)]);
    w.split.draw(d, (148, sw), "near the 10.2k of the datasheet".into());
    let why = format!(
        "about {} are left of them all at this voltage; the loop is worked out with that",
        text(farads, "F")
    );
    output(d, (164, sw), 112, capacitors, w, &why);
    d.shift((4, 0));
    Ok(75)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example of the datasheet has 16.9k, 4.7 nF and 47 pF for 3.3 V and 5 A. It took 30 kHz
    /// after a try on the bench, where the formula gives 25 kHz.
    #[test]
    fn the_loop_is_near_the_example() {
        let l = stable(3.3, 5.0, 130e-6, 2e-3, 420e3);
        assert!((14e3..16e3).contains(&l.ohms), "{}", l.ohms);
        assert!((5e-9..7e-9).contains(&l.farads), "{}", l.farads);
        assert!((45e-12..56e-12).contains(&l.second), "{}", l.second);
    }
}
