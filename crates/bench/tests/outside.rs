//! What is around a board: a panel in the sun, a cell that fills and empties with its charger and its
//! protection, a resistor that feels how warm the cell is, and a sensor for pressure at a cable.

mod common;

use common::{board, part};
use ecad_bench::{Bench, Live, Settings, Touch, Work, pins};
use ecad_board::{Board, NetId};
use ecad_intent::Intent;
use ecad_roles::{Drawn, Roles};
use ecad_rules::{NoShapes, Rules};

fn bare(lib: &str, name: &str, value: &str, nets: &[&str]) -> String {
    let numbers: Vec<String> = (1..=nets.len()).map(|n| n.to_string()).collect();
    let pads: Vec<_> = numbers.iter().zip(nets).map(|(n, net)| (&**n, *net, "", "")).collect();
    part(lib, name, value, &pads).replace(r#" (pinfunction "") (pintype "")"#, "")
}

/// A lamp for the garden, 330 Ω unless told: a panel, a charger for 100 mA, a cell with its protection, a sensor for
/// pressure that runs from the cell, and pads to program it.
fn garden(lamp: &str) -> Board {
    let r = |name: &str, value: &str, a: &str, b: &str| {
        bare("Resistor_SMD:R_0603_1608Metric", name, value, &[a, b])
    };
    let c = |name: &str, value: &str, a: &str| {
        bare("Capacitor_SMD:C_0805_2012Metric", name, value, &[a, "GND"])
    };
    let block = "TerminalBlock:TerminalBlock_1x02";
    let parts = [
        bare(block, "J1", "SOLAR 6V 2W", &["PANEL", "GND"]),
        bare("Diode_SMD:D_SMA", "D1", "B5819W", &["VIN", "PANEL"]),
        bare("Connector:PogoPads_1x02", "J4", "PROG pads", &["VIN", "GND"]),
        c("C1", "10uF", "VIN"),
        bare(
            "Package_SO:SOIC-8-1EP_3.9x4.9mm",
            "U1",
            "TP4056-42-ESOP8",
            &["/TEMP", "/PROG", "GND", "VIN", "+BATT", "/STDBY", "/CHRG", "VIN", "GND"],
        ),
        r("R1", "12k", "/PROG", "GND"),
        r("R6", "4.7k", "VIN", "/TEMP"),
        r("R7", "47k", "/TEMP", "GND"),
        bare(block, "J2", "NTC 10k B3950", &["/TEMP", "GND"]),
        r("R8", "1k", "VIN", "/LA"),
        bare("LED_SMD:LED_0603_1608Metric", "D2", "Red", &["/CHRG", "/LA"]),
        r("R9", "1k", "VIN", "/LB"),
        bare("LED_SMD:LED_0603_1608Metric", "D3", "Green", &["/STDBY", "/LB"]),
        c("C2", "10uF", "+BATT"),
        bare("Connector_JST:JST_PH_B2B", "J3", "18650 3000mAh", &["+BATT", "BAT-"]),
        bare("Package_TO_SOT_SMD:SOT-23-6", "U2", "DW01A", &["/OD", "/CS", "/OC", "/TD", "/DW_VCC", "BAT-"]),
        r("R2", "100", "+BATT", "/DW_VCC"),
        bare("Capacitor_SMD:C_0603_1608Metric", "C3", "100nF", &["/DW_VCC", "BAT-"]),
        r("R3", "1k", "/CS", "GND"),
        bare(
            "Package_SO:TSSOP-8",
            "Q1",
            "FS8205A",
            &["/D", "BAT-", "BAT-", "/OD", "/OC", "GND", "GND", "/D"],
        ),
        r("R4", lamp, "+BATT", "GND"),
        bare("Connector_JST:JST_XH_B3B", "J5", "0.2MPa SENSOR", &["+BATT", "/SENSOR_SIG", "GND"]),
        r("R5", "100k", "/SENSOR_SIG", "GND"),
    ];
    board(&parts)
}

/// Runs the garden lamp, with things set at sensors before.
struct Garden {
    board: Board,
    live: Live,
}

impl Garden {
    fn new() -> Garden {
        Garden::with("330")
    }

    fn with(lamp: &str) -> Garden {
        let board = garden(lamp);
        let roles = Roles::with_pins(&board, &Drawn::default(), &pins(&board, None));
        let intent = Intent::of(&board, &roles, &Rules::load(&board, &NoShapes));
        let settings = Settings::default();
        let bench = Bench::new(&board, &roles, &intent, &settings);
        let (rest, most) = (bench.run(Work::Normal).unwrap(), bench.run(Work::Most).unwrap());
        let live = bench.live(&rest, &most, bench.story(&rest, &most).ok().as_ref()).unwrap();
        Garden { board, live }
    }

    fn feel(&mut self, name: &str, value: f64) -> &mut Garden {
        let which = self.live.feels().iter().position(|f| f.1.name == name);
        self.live.feel(which.unwrap_or_else(|| panic!("no {name}")), value);
        self
    }

    /// Goes on, then takes the mean of the cell for a moment. Milliamperes into the cell.
    fn fills(&mut self, seconds: f64) -> f64 {
        self.live.run(seconds).unwrap();
        self.live.measure();
        self.live.run(0.05).unwrap();
        -1e3 * self.live.stores()[0].amps
    }

    fn volts(&self, net: &str) -> f64 {
        self.live.volts(NetId(self.board.nets.iter().position(|n| n == net).unwrap() as u32)).unwrap()
    }

    fn part(&self, name: &str) -> u32 {
        self.board.footprints.iter().position(|f| f.reference() == name).unwrap() as u32
    }

    fn amps(&self, light: &str) -> f64 {
        let part = self.part(light);
        self.live.lights().iter().find(|l| l.part == part).unwrap().amps
    }
}

/// The lamp takes 3.7 V over 330 Ω, the sensor 5 mA.
const TAKEN: f64 = 11.4 + 5.0;

#[test]
fn everything_is_there_without_any_set_up() {
    let g = Garden::new();
    let names: Vec<_> = g.live.feels().iter().map(|f| f.1.name).collect();
    for name in ["Sun at noon", "Hour", "Charge", "Time runs", "Temperature", "Pressure"] {
        assert_eq!(names.iter().filter(|n| **n == name).count(), 1, "{name} in {names:?}");
    }
    // Nobody programs it outside.
    let is_in = |name: &str| {
        let hands = g.live.hands();
        let hand = hands.iter().find(|h| h.touch == Touch::Plug && h.part == Some(g.part(name)));
        hand.map(|h| h.value > 0.5)
    };
    assert_eq!([is_in("J1"), is_in("J3")], [Some(true); 2]);
    assert_ne!(is_in("J4"), Some(true));
}

#[test]
fn the_sun_fills_the_cell() {
    let mut g = Garden::new();
    // 1200 V over 12 kΩ are 100 mA.
    let noon = g.fills(0.2);
    assert!((noon - (100.0 - TAKEN)).abs() < 4.0, "{noon}");
    assert!(g.amps("D2") > 5e-4 && g.amps("D3") < 1e-5);
    // A panel of 2 W and 6 V has 333 mA in full sun, and 360 mA when it is shorted. In a tenth of it the
    // charger takes nearly all that comes.
    let weak = g.feel("Sun at noon", 100.0).fills(0.2);
    assert!((weak + TAKEN - 34.0).abs() < 4.0, "{weak}");
    let night = g.feel("Hour", 0.0).fills(0.5);
    assert!((night + TAKEN).abs() < 1.0, "{night}");
    assert!(g.volts("PANEL") < 1.0 && g.amps("D2") < 1e-5);
}

#[test]
fn a_panel_has_the_curve_of_a_diode() {
    let mut g = Garden::new();
    // Nothing is taken but by the lights and the divider, so nearly 1.2 times 6 V.
    let open = g.feel("Temperature", 80.0).fills(0.2);
    assert!(open < 0.0);
    assert!((7.1..7.21).contains(&g.volts("PANEL")), "{}", g.volts("PANEL"));
    // A tenth of an ampere takes 0.15 V of that.
    g.feel("Temperature", 25.0).fills(0.2);
    assert!((7.0..7.1).contains(&g.volts("PANEL")), "{}", g.volts("PANEL"));
}

#[test]
fn a_cell_that_is_too_cold_or_too_hot_is_not_charged() {
    let mut g = Garden::new();
    for (celsius, is_charged) in [(-15.0, false), (25.0, true), (70.0, false), (30.0, true)] {
        let fills = g.feel("Temperature", celsius).fills(0.2);
        assert_eq!(fills > 0.0, is_charged, "{celsius} °C: {fills} mA");
    }
}

#[test]
fn a_day_goes_by_in_seconds() {
    let mut g = Garden::new();
    g.feel("Charge", 50.0).feel("Hour", 0.0).feel("Time runs", 3600.0);
    g.live.run(6.0).unwrap();
    // 5 mA for the sensor and 11 for the lamp, for six hours, out of 3 Ah.
    let morning = g.live.stores()[0].charge;
    assert!((morning - (50.0 - 6.0 * TAKEN / 30.0)).abs() < 0.3, "{morning}");
    let hour = g.live.feels().iter().find(|f| f.1.name == "Hour").unwrap().1.value;
    assert!((hour - 6.0).abs() < 0.05, "{hour}");
    g.live.run(12.0).unwrap();
    let evening = g.live.stores()[0].charge;
    // At most twelve hours at 100 mA, and some less, as the sun is low at both ends.
    let most = morning + 12.0 * (100.0 - TAKEN) / 30.0;
    assert!((most - 6.0..most - 1.0).contains(&evening), "{evening} of {most}");
}

#[test]
fn a_full_cell_is_left_alone() {
    let mut g = Garden::new();
    g.feel("Charge", 99.0).feel("Time runs", 3600.0);
    g.live.run(5.0).unwrap();
    assert!(g.volts("+BATT") < 4.25);
    let charge = g.live.stores()[0].charge;
    assert!((95.0..101.0).contains(&charge), "{charge}");
}

#[test]
fn an_empty_cell_is_cut_off_and_comes_back_with_the_sun() {
    for (lamp, comes_back) in [("4.7k", true), ("330", false)] {
        let mut g = Garden::with(lamp);
        g.feel("Hour", 0.0).feel("Charge", 0.0);
        g.live.run(0.5).unwrap();
        // Its protection opened, so the lamp has nothing left.
        assert!(g.volts("+BATT") < 0.5, "{}", g.volts("+BATT"));
        let gone = -g.fills(0.1);
        assert!(gone < 0.1, "{gone} mA");
        // An empty cell gets 10 mA at first. A lamp that takes more than that leaves it nothing.
        let back = g.feel("Hour", 12.0).fills(1.0);
        assert_eq!((2.0..10.0).contains(&back), comes_back, "{lamp}: {back}");
    }
}

#[test]
fn a_sensor_tells_the_pressure() {
    let mut g = Garden::new();
    for (kpa, part) in [(0.0, 0.1), (100.0, 0.5), (200.0, 0.9)] {
        g.feel("Pressure", kpa).live.run(0.1).unwrap();
        let says = g.volts("/SENSOR_SIG") / g.volts("+BATT");
        assert!((says - part).abs() < 0.005, "{kpa} kPa: {says}");
    }
}

#[test]
fn tells_how_long_a_cell_lasts() {
    let mut g = Garden::new();
    g.feel("Hour", 0.0);
    g.live.run(1.0).unwrap();
    assert_eq!(g.live.stores()[0].hours, None);
    g.live.run(5.0).unwrap();
    // 1500 mAh are left of 3000.
    let hours = g.live.stores()[0].hours.unwrap();
    assert!((hours - 1500.0 / TAKEN).abs() < 3.0, "{hours}");
}
