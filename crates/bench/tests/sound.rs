//! What loudspeakers and buzzers on running boards sound like.

mod common;

use common::{part, two};
use ecad_bench::{Heard, Likeness, read_firmware};

#[path = "../../mcu/tests/flash/mod.rs"]
#[allow(dead_code)]
mod flash;
#[path = "common/table.rs"]
mod table;
use table::{Table, capacitor, close, plug, resistor};

fn power(samples: &[[f32; 2]]) -> f64 {
    samples.iter().map(|s| f64::from(s[0]).powi(2)).sum::<f64>() / samples.len() as f64
}

fn heard(t: &mut Table) -> Heard {
    let mut all = t.live.heard();
    assert_eq!(all.len(), 1);
    all.remove(0)
}

/// An NE555 with 2.2 kΩ, 6.8 kΩ and 33 nF, and a buzzer at it.
#[test]
fn a_buzzer_at_a_555() {
    let pads = [
        ("1", "GND", "GND", "power_in"),
        ("2", "/T", "", "passive"),
        ("3", "/OUT", "", "passive"),
        ("4", "+5V", "", "passive"),
        ("5", "/CV", "", "passive"),
        ("6", "/T", "", "passive"),
        ("7", "/D", "", "passive"),
        ("8", "+5V", "VCC", "power_in"),
    ];
    let mut t = Table::new(&[
        plug("5V"),
        part("Package_SO:SOIC-8", "U1", "TLC555", &pads),
        resistor("R1", "2.2k", "+5V", "/D"),
        resistor("R2", "6.8k", "/D", "/T"),
        capacitor("C1", "33nF NP0", "/T"),
        capacitor("C2", "10nF", "/CV"),
        two("Buzzer_Beeper:MagneticBuzzer_ProSignal_ABT-410-RC", "BZ1", "Passive buzzer", "/OUT", "GND"),
    ]);
    t.run(0.3);
    let own = heard(&mut t);
    let hertz = 1.0 / (std::f64::consts::LN_2 * (2.2e3 + 2.0 * 6.8e3) * 33e-9);
    close(own.hertz.unwrap(), hertz, 0.01);
    assert_eq!((own.name, own.samples.len()), ("Buzzer", 14_400));
    assert!(power(&own.samples[4800..]) > 1e-3);
    t.run(0.1);
    assert_eq!(heard(&mut t).samples.len(), 4800);
}

/// One with a tone of its own right at the supply, with its plus as its pins say.
#[test]
fn a_buzzer_with_its_own_tone() {
    for (a, b, hertz) in [("+5V", "GND", Some(2300.0)), ("GND", "+5V", None)] {
        let pads = [("1", a, "+", "passive"), ("2", b, "-", "passive")];
        let buzzer = part("Buzzer_Beeper:Buzzer_12x9.5RM7.6", "BZ1", "TMB12A05", &pads);
        let mut t = Table::new(&[plug("5V"), buzzer, resistor("R1", "1k", "+5V", "GND")]);
        t.run(0.1);
        assert_eq!(heard(&mut t).hertz, hertz);
    }
}

/// An ESP32-C6 that sends a square of 8192 to the left and 4096 to the right, an amplifier that takes
/// both or one, and a loudspeaker of 8 Ω.
fn with_amplifier(mode: &str) -> Table {
    let numbers: Vec<String> = (1..=29).map(|n| n.to_string()).collect();
    let pads: Vec<_> = (1..=29)
        .zip(&numbers)
        .map(|(n, name)| match n {
            1 | 28 | 29 => (&**name, "GND", "GND", "power_in"),
            2 => (&**name, "+3.3V", "3V3", "power_in"),
            3 => (&**name, "+3.3V", "", "passive"),
            6 => (&**name, "/BITS", "", "passive"),
            7 => (&**name, "/SIDE", "", "passive"),
            16 => (&**name, "/DATA", "", "passive"),
            _ => (&**name, "", "", "passive"),
        })
        .collect();
    let amplifier = [
        ("1", "/DATA", "DIN", "input"),
        ("2", "", "GAIN_SLOT", "input"),
        ("3", "GND", "GND", "power_in"),
        ("4", "/MODE", "~{SD_MODE}", "input"),
        ("7", "+3.3V", "VDD", "power_in"),
        ("9", "/P", "OUTP", "output"),
        ("10", "/N", "OUTN", "output"),
        ("14", "/SIDE", "LRCLK", "input"),
        ("16", "/BITS", "BCLK", "input"),
    ];
    Table::new(&[
        plug("3.3V"),
        part("RF_Module:ESP32-C6-WROOM-1", "U1", "ESP32-C6-WROOM-1-N8", &pads),
        capacitor("C1", "10uF", "+3.3V"),
        part("Package_DFN_QFN:TQFN-16", "U2", "MAX98357A", &amplifier),
        resistor("R1", mode, "/MODE", "+3.3V"),
        two("Connector_JST:JST_PH_2", "LS1", "8Ω 1W", "/P", "/N"),
    ])
}

#[test]
fn an_esp32_plays_over_an_amplifier() {
    let run = |mode: &str, probe: &str| {
        let mut t = with_amplifier(mode);
        let part = t.live.processors()[0].part;
        t.live.load(part, &read_firmware(&flash::flash_with(&flash::PLAYER)).unwrap()).unwrap();
        if !probe.is_empty() {
            t.live.watch(&[t.net(probe)]);
        }
        t.run(0.03);
        let most = t.live.seen().volts[..].first().map_or(0.0, |v| v.iter().copied().fold(0.0, f64::max));
        t.live.watch(&[]);
        t.run(0.17);
        let own = heard(&mut t);
        assert_eq!(own.name, "Loudspeaker");
        (own, t, most)
    };
    // 1 kΩ to its supply: the left side. 634 kΩ: both. 200 kΩ: the right one.
    for (mode, part) in [("1k", 0.25), ("634k", 0.1875), ("200k", 0.125)] {
        let (own, t, _) = run(mode, "");
        close(own.hertz.unwrap(), 44_099.6 / 64.0, 0.01);
        // 2.1 dBV and 9 dB for the largest tone.
        close(own.volts, part * 10f64.powf(11.1 / 20.0) * 2f64.sqrt(), 0.03);
        assert!(t.live.warnings().is_empty(), "{:?}", t.live.warnings());
        assert!(t.live.marks().iter().any(|m| m.like == Likeness::Near && m.says.contains("TDM")));
    }
    // The same with each edge, and with somebody who looks at an output.
    let (whole, ..) = run("1k", "");
    for probe in ["/DATA", "/P"] {
        let (own, _, most) = run("1k", probe);
        // After its start, where it needs a moment to see how it is set.
        let far = whole.samples.iter().zip(&own.samples).skip(3000);
        let far = far.map(|(a, b)| (a[0] - b[0]).abs()).fold(0.0, f32::max);
        assert!(far < 0.02, "{far} {probe}");
        if probe == "/P" {
            close(most, 3.3 / 2.0 + 0.25 * 5.07 / 2.0, 0.02);
        }
    }
}
