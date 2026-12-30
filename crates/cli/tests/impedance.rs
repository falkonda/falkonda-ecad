//! `ecad impedance`: what is wrong with a supply, and the files for other programs.

use std::process::Command;

/// A chip whose only capacitor is far too small, on long tracks from a plug.
fn board() -> String {
    let part = |lib: &str, name: &str, value: &str, x: f64, kind: &str| {
        let pad = |n: usize, y: f64| {
            let (net, pin) = [("+5V", "VDD"), ("GND", "GND")][n - 1];
            format!(
                r#"(pad "{n}" smd rect (at 0 {y}) (size 1 1) (layers "F.Cu" "F.Mask") (net "{net}") (pinfunction "{pin}") (pintype "{kind}"))"#
            )
        };
        format!(
            r#"(footprint "{lib}" (layer "F.Cu") (at {x} 10) (property "Reference" "{name}" (at 0 0) (layer "F.SilkS"))
            (property "Value" "{value}" (at 0 0) (layer "F.Fab")) {}{})"#,
            pad(1, -1.5),
            pad(2, 1.5)
        )
    };
    let track = |y: f64, net: &str| {
        format!(r#"(segment (start 5 {y}) (end 35 {y}) (width 0.3) (layer "F.Cu") (net "{net}"))"#)
    };
    let corners = "(xy 1 1) (xy 39 1) (xy 39 19) (xy 1 19)";
    format!(
        r#"(kicad_pcb (version 20260206) (generator "test") (general (thickness 1.6))
        (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (25 "Edge.Cuts" user))
        (gr_rect (start 0 0) (end 40 20) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts"))
        {}{}{}{}{}
        (zone (net "GND") (layer "B.Cu") (hatch edge 0.5) (connect_pads (clearance 0.2)) (min_thickness 0.2)
        (fill yes (thermal_gap 0.2) (thermal_bridge_width 0.3))
        (polygon (pts {corners})) (filled_polygon (layer "B.Cu") (pts {corners}))))"#,
        part("Connector_JST:JST_XH_1x02", "J1", "Power", 5.0, "passive"),
        part("Capacitor_SMD:C_0603", "C1", "10nF", 33.0, "passive"),
        part("Package_SO:SOIC-8", "U1", "STM32F405RGT6", 35.0, "power_in"),
        track(8.5, "+5V"),
        track(11.5, "GND"),
    )
}

#[test]
fn a_poor_supply_is_told_and_written() {
    let at = std::env::temp_dir().join(format!("ecad-impedance-{}", std::process::id()));
    std::fs::create_dir_all(&at).unwrap();
    let file = at.join("a.kicad_pcb");
    std::fs::write(&file, board()).unwrap();
    let ecad = |words: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ecad"));
        let out = command.current_dir(&at).arg("impedance").arg(&file).args(words).output().unwrap();
        let said = [out.stdout, out.stderr].map(|w| String::from_utf8(w).unwrap()).concat();
        (out.status.success(), said)
    };
    let (done, said) = ecad(&[]);
    assert!(done && said.contains("too high") && said.contains("To do: "), "{said}");
    // A chip that hardly changes its current is happy with that.
    let (done, said) = ecad(&["--step", "U1=100u"]);
    assert!(done && said.contains("All is well on +5V"), "{said}");
    let (done, said) = ecad(&["U1", "--allow", "50%", "--step", "U1=100u"]);
    assert!(done && said.contains("fine") && said.contains("Capacitors as they are here"), "{said}");

    let (done, said) = ecad(&["U1", "--table", "a.csv", "--to", "a.s1p", "--picture", "a.svg"]);
    assert!(done, "{said}");
    let read = |name: &str| std::fs::read_to_string(at.join(name)).unwrap();
    let table = read("a.csv");
    assert!(table.starts_with("hertz,\"+5V at U1 ohms\""), "{table}");
    assert_eq!(table.lines().count(), 122);
    assert!(read("a.s1p").lines().any(|l| l.starts_with('#')));
    assert!(read("a.svg").contains("+5V at U1: "));

    for (words, wrong) in [
        (["--allow", "0"], "--allow"),
        (["--step", "U7=1"], "no part U7"),
        (["--no", "x"], "unknown option"),
    ] {
        let (done, said) = ecad(&words);
        assert!(!done && said.contains(wrong), "{said}");
    }
    std::fs::remove_dir_all(&at).unwrap();
}
