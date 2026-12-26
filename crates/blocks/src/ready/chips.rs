//! What the datasheets say about the chips of the ready blocks. Nothing here is a guess: what a
//! datasheet leaves open is asked back to the person as something to check.

/// A linear regulator with a fixed output.
pub struct Linear {
    pub symbol: &'static str,
    pub volts: f64,
    pub source: &'static str,
    /// The input it works with.
    pub input: (f64, f64),
    pub amps: f64,
    /// Currents, and the most that is lost between input and output at each.
    pub dropout: &'static [(f64, f64)],
    /// From the output voltage, as a share of it.
    pub accuracy: f64,
    /// Kelvin per watt from the chip to the air.
    pub thermal: f64,
}

/// A switching regulator that makes a lower voltage. The switches are in the chip.
pub struct Buck {
    pub symbol: &'static str,
    /// The output, if it is fixed.
    pub volts: Option<f64>,
    pub source: &'static str,
    pub input: (f64, f64),
    pub amps: f64,
    pub hertz: f64,
    /// The shortest time that the upper switch can be on, typically.
    pub on_time: f64,
    /// What the upper switch lets through before the chip limits it, at least.
    pub peak: f64,
    pub upper_switch: f64,
    pub thermal: f64,
    /// Lowest, usual and highest voltage of the feedback pin.
    pub feedback: (f64, f64, f64),
    pub rows: &'static [Row],
}

/// A line of the table of recommended parts.
pub struct Row {
    pub volts: f64,
    pub henries: f64,
    /// The lower resistor of the divider. Zero if there is none.
    pub lower: f64,
    /// Beside the upper resistor. Zero if there is none.
    pub forward: f64,
}

const fn row(volts: f64, micro: f64, kilo: f64, pico: f64) -> Row {
    Row { volts, henries: micro * 1e-6, lower: kilo * 1e3, forward: pico * 1e-12 }
}

const AP2112: &str = "Diodes AP2112 datasheet, DS39724 Rev. 2";
const AP6320: &str = "Diodes AP63200/1/3/5 datasheet, DS41326 Rev. 2";

const fn ap2112(symbol: &'static str, volts: f64, dropout: &'static [(f64, f64)]) -> Linear {
    let input = (2.5, 6.0);
    Linear {
        symbol,
        volts,
        source: AP2112,
        input,
        amps: 0.6,
        dropout,
        accuracy: 0.015,
        thermal: 184.0,
    }
}

const LOW: &[(f64, f64)] = &[(0.01, 0.008), (0.3, 0.2), (0.6, 0.4)];

pub const LINEAR: &[Linear] = &[
    ap2112("Regulator_Linear:AP2112K-1.2", 1.2, &[(0.6, 1.3)]),
    ap2112("Regulator_Linear:AP2112K-1.8", 1.8, &[(0.6, 0.7)]),
    ap2112("Regulator_Linear:AP2112K-2.5", 2.5, LOW),
    ap2112("Regulator_Linear:AP2112K-2.6", 2.6, LOW),
    ap2112("Regulator_Linear:AP2112K-3.3", 3.3, LOW),
];

const fn ap6320(
    symbol: &'static str,
    volts: Option<f64>,
    hertz: f64,
    feedback: (f64, f64, f64),
    rows: &'static [Row],
) -> Buck {
    Buck {
        symbol,
        volts,
        source: AP6320,
        input: (3.8, 32.0),
        amps: 2.0,
        hertz,
        on_time: 80e-9,
        peak: 2.5,
        upper_switch: 0.125,
        thermal: 89.0,
        feedback,
        rows,
    }
}

pub const BUCK: &[Buck] = &[
    ap6320(
        "Regulator_Switching:AP63203WU",
        Some(3.3),
        1.1e6,
        (3.27, 3.3, 3.33),
        &[row(3.3, 3.9, 0.0, 0.0)],
    ),
    ap6320(
        "Regulator_Switching:AP63205WU",
        Some(5.0),
        1.1e6,
        (4.95, 5.0, 5.05),
        &[row(5.0, 4.7, 0.0, 0.0)],
    ),
    ap6320(
        "Regulator_Switching:AP63200WU",
        None,
        500e3,
        (0.792, 0.8, 0.808),
        &[
            row(1.2, 2.2, 62.0, 100.0),
            row(1.5, 2.2, 62.0, 100.0),
            row(1.8, 3.3, 62.0, 100.0),
            row(2.5, 3.3, 62.0, 100.0),
            row(3.3, 6.8, 62.0, 100.0),
            row(5.0, 10.0, 30.0, 100.0),
            row(12.0, 10.0, 18.0, 56.0),
        ],
    ),
];

/// A linear regulator with little noise, set by two resistors. A negative one has its values
/// without their signs.
pub struct Quiet {
    pub symbol: &'static str,
    pub value: &'static str,
    pub source: &'static str,
    pub input: (f64, f64),
    pub amps: f64,
    /// Outputs, and the most that is lost at the full current with this output or a higher one.
    pub dropout: &'static [(f64, f64)],
    pub feedback: (f64, f64, f64),
    /// The lower resistor of the divider.
    pub lower: f64,
    pub thermal: f64,
    /// Outputs, and the usual noise at each, from 10 Hz to 100 kHz.
    pub noise: &'static [(f64, f64)],
}

pub const QUIET: Quiet = Quiet {
    symbol: "SGMicro_Linear_Regulators:SGM2211-ADJ",
    value: "SGM2211-ADJ",
    source: "SGMICRO SGM2211 datasheet, Rev. B",
    input: (2.7, 20.0),
    amps: 0.5,
    dropout: &[(0.0, 0.73), (3.0, 0.68), (5.0, 0.58)],
    feedback: (1.181, 1.2, 1.219),
    lower: 10e3,
    thermal: 144.7,
    noise: &[(1.2, 9.3e-6), (2.8, 11e-6), (5.0, 14e-6)],
};

pub const QUIET_NEGATIVE: Quiet = Quiet {
    symbol: "SGMicro_Linear_Regulators:SGM2209-ADJ_SOT-23-5",
    value: "SGM2209-ADJ",
    source: "SGMICRO SGM2209 datasheet, April 2024",
    // At its full current it needs more than the 2.7 V at which it starts to work.
    input: (3.3, 24.0),
    amps: 0.5,
    dropout: &[(0.0, 0.55), (5.0, 0.42)],
    feedback: (1.182, 1.2, 1.218),
    lower: 13e3,
    thermal: 186.0,
    noise: &[(1.2, 10.5e-6), (2.5, 12e-6), (5.0, 16e-6)],
};

/// Turns a voltage into the same below ground, by moving charge in a capacitor.
pub struct Pump {
    pub symbol: &'static str,
    pub value: &'static str,
    pub source: &'static str,
    pub input: (f64, f64),
    pub amps: f64,
    /// Of its output, at most.
    pub ohms: f64,
    /// From top to bottom, at its full current.
    pub ripple: f64,
    /// The most that its enable pin bears in use, and what switches it on.
    pub enable: (f64, f64),
    pub thermal: f64,
}

pub const PUMP: Pump = Pump {
    symbol: "SGMicro_DC-DC_Converters:SGM3209",
    value: "SGM3209",
    source: "SGMICRO SGM3209 datasheet, Rev. A.2",
    input: (3.0, 18.0),
    amps: 0.1,
    ohms: 19.0,
    ripple: 0.25,
    enable: (5.5, 1.4),
    thermal: 130.3,
};

/// A finished converter with three pins, coil inside.
pub struct Module {
    pub symbol: &'static str,
    pub source: &'static str,
    pub volts: f64,
    pub input: (f64, f64),
    pub amps: f64,
    /// From the output voltage at most, as a share of it.
    pub accuracy: f64,
    /// What it gives below ground, if its maker allows that.
    pub below: Option<f64>,
}

const E05: &str = "RECOM R-78E-0.5 datasheet, 9/2025";
const E10: &str = "RECOM R-78E-1.0 datasheet, 9/2024";
const B20: &str = "RECOM R-78B-2.0 datasheet, 5/2021";

const fn e05(symbol: &'static str, volts: f64, low: f64) -> Module {
    let input = (low, 28.0);
    Module { symbol, source: E05, volts, input, amps: 0.5, accuracy: 0.03, below: None }
}

const fn e10(symbol: &'static str, volts: f64, low: f64) -> Module {
    let input = (low, 28.0);
    Module { symbol, source: E10, volts, input, amps: 1.0, accuracy: 0.05, below: None }
}

const fn b20(symbol: &'static str, volts: f64, low: f64) -> Module {
    let input = (low, 32.0);
    Module { symbol, source: B20, volts, input, amps: 2.0, accuracy: 0.02, below: Some(1.0) }
}

/// The smaller ones first.
pub const MODULES: &[Module] = &[
    e05("Converter_DCDC:R-78E3.3-0.5", 3.3, 6.0),
    e05("Converter_DCDC:R-78E5.0-0.5", 5.0, 7.0),
    e05("Converter_DCDC:R-78E9.0-0.5", 9.0, 12.0),
    e05("Converter_DCDC:R-78E12-0.5", 12.0, 15.0),
    e05("Converter_DCDC:R-78E15-0.5", 15.0, 18.0),
    e10("Converter_DCDC:R-78E3.3-1.0", 3.3, 7.0),
    e10("Converter_DCDC:R-78E5.0-1.0", 5.0, 8.0),
    b20("Converter_DCDC:R-78B1.2-2.0", 1.2, 4.75),
    b20("Converter_DCDC:R-78B1.5-2.0", 1.5, 4.75),
    b20("Converter_DCDC:R-78B1.8-2.0", 1.8, 4.75),
    b20("Converter_DCDC:R-78B2.5-2.0", 2.5, 4.75),
    b20("Converter_DCDC:R-78B3.3-2.0", 3.3, 4.75),
    b20("Converter_DCDC:R-78B5.0-2.0", 5.0, 6.5),
    b20("Converter_DCDC:R-78B9.0-2.0", 9.0, 11.0),
    b20("Converter_DCDC:R-78B12-2.0", 12.0, 15.0),
    b20("Converter_DCDC:R-78B15-2.0", 15.0, 18.0),
];

/// A switching regulator for more current. Its values are the worst ones of its datasheet.
pub struct Strong {
    pub symbol: &'static str,
    pub value: &'static str,
    pub source: &'static str,
    pub input: (f64, f64),
    pub output: (f64, f64),
    pub amps: f64,
    pub hertz: f64,
    /// The shortest time that the upper switch can be on. `None` if the datasheet doesn't say.
    pub on_time: Option<f64>,
    /// The largest share of the time that the upper switch can be on.
    pub most_on: f64,
    pub peak: f64,
    /// Ohms of the upper and the lower switch. Without a lower one there is a diode.
    pub switches: (f64, Option<f64>),
    pub thermal: f64,
    pub feedback: (f64, f64, f64),
}

pub const ISL8026: Strong = Strong {
    symbol: "Renesas_Power_Management:ISL8026",
    value: "ISL8026",
    source: "Renesas ISL8026 datasheet, FN8736 Rev. 2.00",
    input: (2.5, 5.5),
    output: (0.8, 3.6),
    amps: 6.0,
    hertz: 1e6,
    on_time: Some(140e-9),
    most_on: 1.0,
    peak: 7.5,
    switches: (0.063, Some(0.03)),
    thermal: 47.0,
    feedback: (0.591, 0.6, 0.606),
};

pub const ISL85003: Strong = Strong {
    symbol: "Renesas_Power_Management:ISL85003_DFN-12",
    value: "ISL85003",
    source: "Renesas ISL85003 datasheet, FN7968 Rev. 3.02",
    input: (4.5, 18.0),
    output: (0.8, 5.0),
    amps: 3.0,
    hertz: 500e3,
    on_time: Some(140e-9),
    // It is off for 180 ns at least, at up to 600 kHz.
    most_on: 0.89,
    peak: 4.0,
    switches: (0.11, Some(0.075)),
    thermal: 49.0,
    feedback: (0.792, 0.8, 0.808),
};

pub const SGM61450: Strong = Strong {
    symbol: "SGMicro_DC-DC_Converters:SGM61450",
    value: "SGM61450",
    source: "SGMICRO SGM61450 datasheet, Rev. A.4",
    input: (4.5, 42.0),
    output: (0.8, 24.0),
    amps: 5.0,
    hertz: 420e3,
    on_time: None,
    most_on: 1.0,
    peak: 6.2,
    switches: (0.13, None),
    thermal: 40.0,
    feedback: (0.789, 0.8, 0.824),
};
