//! Whole schematics.

use ecad_schematic::{Design, Nets};
use ecad_sim::Samples;
use ecad_simulate::{
    Also, Ask, Circuit, Curve, Drive, Found, Sources, Study, Unit, View, Workbook,
};
use std::fmt::Write;
use std::path::{Path, PathBuf};

/// A folder that is gone after the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let temp = dunce::canonicalize(std::env::temp_dir()).unwrap();
        let path = temp.join(format!("ecad-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Folder(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The reference, the fields, and the net of each pin.
type Part<'a> = (&'a str, &'a [(&'a str, &'a str)], &'a [&'a str]);

fn page(parts: &[Part], texts: &str) -> String {
    let (mut library, mut symbols) = (String::new(), String::new());
    for (i, (reference, fields, nets)) in parts.iter().enumerate() {
        let x = 25.4 * (i + 1) as f64;
        let mut pins = String::new();
        for (k, net) in nets.iter().enumerate() {
            let y = 2.54 * k as f64;
            let _ = write!(
                pins,
                "(pin passive line (at 0 -{y} 0) (length 1.27) (name \"~\") (number \"{}\"))",
                k + 1
            );
            let _ =
                write!(symbols, "(global_label \"{net}\" (shape input) (at {x} {} 0))", 50.0 + y);
        }
        let _ = write!(library, "(symbol \"L:P{i}\" (symbol \"P{i}_1_1\" {pins}))");
        let field = |(name, value): &(&str, &str)| {
            let value = value.replace('\\', "\\\\").replace('"', "\\\"");
            format!("(property \"{name}\" \"{value}\" (at 0 0 0))")
        };
        let fields: String = fields.iter().map(field).collect();
        let _ = write!(
            symbols,
            "(symbol (lib_id \"L:P{i}\") (at {x} 50 0) (unit 1) (exclude_from_sim no)
             (in_bom yes) (on_board yes) (uuid \"{i:08}-0000-0000-0000-000000000000\")
             (property \"Reference\" \"{reference}\" (at 0 0 0)) {fields}
             (instances (project \"t\" (path \"/a\" (reference \"{reference}\") (unit 1)))))"
        );
    }
    format!(
        "(kicad_sch (version 20250114) (generator \"eeschema\") (uuid \"a\") (paper \"A4\")
         (lib_symbols {library}) {symbols} {texts}
         (sheet_instances (path \"/\" (page \"1\"))))"
    )
}

fn circuit(folder: &Path, page: &str) -> Circuit {
    let path = folder.join("t.kicad_sch");
    std::fs::write(&path, page).unwrap();
    let design = Design::load(&path).unwrap();
    Circuit::new(&design, &Nets::new(&design), &Sources::of(&design))
}

#[test]
fn writes_a_netlist() {
    let folder = Folder::new("simulate");
    let library = ".subckt amp in out vcc params: gain=10\nE1 out 0 in 0 {gain}\n.ends\n\
                   .model fast D (is=1p cjo=4p)\n";
    std::fs::write(folder.0.join("parts.lib"), library).unwrap();
    let of_library = |name| [("Sim.Library", "parts.lib"), ("Sim.Name", name)];
    let amplifier = [&of_library("amp")[..], &[("Sim.Params", "gain=1M")]].concat();
    let diode = [&of_library("fast")[..], &[("Sim.Params", "rs=2"), ("Sim.Pins", "1=K 2=A")]];
    let sine = [
        ("Sim.Device", "V"),
        ("Sim.Type", "SIN"),
        ("Sim.Params", "ampl=1 f=1k"),
        ("Value", "${SIM.PARAMS}"),
    ];
    let old = [
        ("Spice_Primitive", "D"),
        ("Spice_Model", "fast"),
        ("Spice_Lib_File", "parts.lib"),
        ("Value", "x"),
    ];
    let parts: [Part; 8] = [
        ("R1", &[("Value", "4k7")], &["in", "GND"]),
        ("V1", &sine, &["in", "GND"]),
        ("U1", &amplifier, &["in", "out", "+5V"]),
        ("D1", &diode.concat(), &["out", "~{EN}"]),
        ("D2", &old, &["out", "GND"]),
        ("C1", &[("Value", "100nF")], &["~{EN}", "GND"]),
        ("J1", &[("Value", "Plug")], &["in", "out"]),
        ("U2", &of_library("other"), &["in", "out", "+5V"]),
    ];
    let texts = "(text \".tran 1u 10m\" (exclude_from_sim no) (at 10 10 0))
                 (text \".ac dec 10 1 1k\" (exclude_from_sim yes) (at 10 20 0))
                 (text \"Some notes\" (exclude_from_sim no) (at 10 30 0))";
    let circuit = circuit(&folder.0, &page(&parts, texts));
    let start = format!(".title KiCad schematic\n.include \"{}/parts.lib\"\n", folder.0.display()).replace('\\', "/");
    let wanted = start
        + ".model D1.fast D\n+              is=1p\n+              rs=2\n\
           +              cjo=4p\n.tran 1u 10m\n\
           R1 in GND 4.7k\nV1 in GND DC 0 SIN( 0 1 1k )\nXU1 in out +5V amp gain=1Meg\n\
           D1 _EN out D1.fast\nD2 out GND fast\nC1 _EN GND 100n\n.end\n";
    assert_eq!(circuit.to_spice(), wanted);
    let problems: Vec<&str> = circuit.problems.iter().map(|p| p.text.as_str()).collect();
    assert_eq!(
        problems,
        ["J1: it has no simulation model", "U2: `parts.lib` has no model `other`"]
    );
    assert_eq!(circuit.find("u1").unwrap().model.get("gain"), "1M");
}

/// `ECAD_SCHEMATICS` has the paths of schematics, one on each line.
#[test]
fn reads_real_schematics() {
    let Ok(list) = std::env::var("ECAD_SCHEMATICS") else { return };
    let list = std::fs::read_to_string(list).unwrap();
    let (mut items, mut left_out) = (0, 0);
    for path in list.lines() {
        let Ok(design) = Design::load(Path::new(path)) else { continue };
        let circuit = Circuit::new(&design, &Nets::new(&design), &Sources::of(&design));
        assert!(circuit.to_spice().ends_with(".end\n"), "{path}");
        items += circuit.items.len();
        left_out += circuit.problems.iter().filter(|p| p.is_left_out).count();
    }
    println!("{items} parts, {left_out} are left out");
}

/// Runs a circuit and gives the last value of each signal.
fn last(circuit: &Circuit, folder: &Path, command: &str, signals: &[&str]) -> Vec<(f64, Unit)> {
    let design = Design::load(&folder.join("t.kicad_sch")).unwrap();
    let study = Study::new(circuit, &Sources::of(&design), Some(command)).unwrap();
    let signals: Vec<String> = signals.iter().map(|signal| (*signal).to_owned()).collect();
    let record = study.run(&study.commands[0], &signals, &mut |_| true).unwrap();
    assert_eq!(record.problems, Vec::<String>::new());
    let value = |curve: &Curve| match &curve.samples {
        Samples::Real(values) => (*values.last().unwrap(), curve.unit),
        Samples::Complex(values) => (values.last().unwrap().magnitude(), curve.unit),
    };
    record.curves.iter().map(value).collect()
}

#[test]
fn shows_signals() {
    let folder = Folder::new("signals");
    // The load inside is on two pins and on ground, which is no pin.
    let library = ".subckt load a b c\nR1 a m 1k\nR2 m b 1k\nR3 m 0 1k\nX1 c inner\n.ends\n\
                   .subckt inner c\nR1 c 0 1k\n.ends\n";
    std::fs::write(folder.0.join("parts.lib"), library).unwrap();
    let load = [("Sim.Library", "parts.lib"), ("Sim.Name", "load")];
    let source = [("Sim.Device", "V"), ("Sim.Type", "DC"), ("Sim.Params", "dc=3 ac=1")];
    let parts: [Part; 4] = [
        ("V1", &source, &["/supply+", "GND"]),
        ("R1", &[("Value", "1k")], &["/supply+", "/a{slash}b"]),
        ("R2", &[("Value", "2k")], &["/a{slash}b", "GND"]),
        // Two pins on the same net, which share the current.
        ("U1", &load, &["/supply+", "GND", "/supply+"]),
    ];
    let circuit = circuit(&folder.0, &page(&parts, ""));
    let design = Design::load(&folder.0.join("t.kicad_sch")).unwrap();
    let study = Study::new(&circuit, &Sources::of(&design), Some(".op")).unwrap();
    let all =
        "V(/a/b) V(/supply+) I(R1) I(R2) I(U1:a) I(U1:b) I(U1:c) I(V1) P(R1) P(R2) P(U1) P(V1)";
    assert_eq!(study.signals(".op").unwrap().join(" "), all);
    assert!(!study.signals(".ac dec 1 1 10").unwrap().join(" ").contains("P("));

    let (volt, ampere, watt) = (Unit::VOLT, Unit::AMPERE, Unit::WATT);
    let checks = [
        ("V(/supply+)", 3.0, volt),
        ("v(\"supply+\")", 3.0, volt),
        ("V(/a{slash}b)", 2.0, volt),
        ("V(/supply+, /a/b)", 1.0, volt),
        ("V(R1)", 1.0, volt),
        ("V(U1:a)", 3.0, volt),
        ("I(R1)", 1e-3, ampere),
        ("I(U1:a)", 2e-3, ampere),
        ("i(xu1:B)", -1e-3, ampere),
        ("I(U1:3)", 3e-3, ampere),
        ("I(xu1.r3)", 1e-3, ampere),
        ("I(V1)", -6e-3, ampere),
        ("P(R1)", 1e-3, watt),
        ("P(U1)", 15e-3, watt),
        ("P(U1) + P(V1) + P(R1) + P(R2)", 0.0, watt),
        ("V(R1)/I(R1)", 1e3, Unit::OHM),
        ("2*V(/a/b)-1.5e0", 2.5, volt),
        ("abs(v1:power)", 18e-3, watt),
        ("db(V(/supply+)/V(/a/b))", 20.0 * 1.5f64.log10(), Unit::Decibel),
        ("V(R1) > 0.5 ? 1 : 0", 1.0, Unit::NONE),
        ("max(V(R1), V(R2))", 2.0, volt),
    ];
    let signals = checks.map(|(signal, ..)| signal);
    let found = last(&circuit, &folder.0, ".op", &signals);
    for ((signal, value, unit), found) in checks.iter().zip(found) {
        assert!((found.0 - value).abs() < 1e-9 && found.1 == *unit, "{signal}: {found:?}");
    }
    let small = ["V(/a/b)", "vdb(/a/b)", "V(/a/b)/V(/supply+)", "I(U1:a)"];
    let small = last(&circuit, &folder.0, ".ac lin 1 1k 1k", &small);
    let expected = [2.0 / 3.0, 20.0 * (2.0f64 / 3.0).log10(), 2.0 / 3.0, 2e-3 / 3.0];
    for (found, value) in small.iter().zip(expected) {
        assert!((found.0 - value).abs() < 1e-9, "{found:?} {value}");
    }
}

#[test]
fn follows_a_transient() {
    let folder = Folder::new("transient");
    let parts: [Part; 3] = [
        (
            "V1",
            &[
                ("Sim.Device", "V"),
                ("Sim.Type", "PULSE"),
                ("Sim.Params", "y1=0 y2=1 tr=1n tf=1n tw=1"),
            ],
            &["/in", "GND"],
        ),
        ("R1", &[("Value", "1k")], &["/in", "/out"]),
        ("C1", &[("Value", "1u")], &["/out", "GND"]),
    ];
    let texts = "(text \".meas tran tau WHEN V(/out)=0.632120559\\n.tran 10u 5m\" (at 0 0 0))";
    let circuit = circuit(&folder.0, &page(&parts, texts));
    let design = Design::load(&folder.0.join("t.kicad_sch")).unwrap();
    let study = Study::new(&circuit, &Sources::of(&design), None).unwrap();
    assert_eq!(study.commands, [".tran 10u 5m"]);
    let energy = "integ(P(C1))";
    let signals = ["V(/out)", "1u*deriv(V(/out))", "I(C1)", energy, "nothing(1)", "V(/none)"];
    let mut done = 0.0;
    let mut progress = |part| {
        done = part;
        true
    };
    let signals = signals.map(str::to_owned);
    let record = study.run(&study.commands[0], &signals, &mut progress).unwrap();
    assert_eq!((record.problems.len(), done), (2, 1.0));
    let (tau, unit) = study.measures[0].take(&record).unwrap();
    assert!((tau - 1e-3).abs() < 2e-6 && unit == Unit::SECOND, "{tau}");
    let middle = record.axis.len() / 2;
    let value = |curve: usize, at: usize| match &record.curves[curve].samples {
        Samples::Real(values) => values[at],
        Samples::Complex(_) => f64::NAN,
    };
    assert!((value(1, middle) / value(2, middle) - 1.0).abs() < 1e-3);
    // Half a microjoule is in the capacitor when it is full.
    let end = value(0, record.axis.len() - 1);
    assert!((value(3, record.axis.len() - 1) / (0.5e-6 * end * end) - 1.0).abs() < 1e-3);
    assert_eq!(record.curve(energy).unwrap().unit.symbol(), "J");
}

#[test]
fn finds_the_workbook() {
    let folder = Folder::new("workbook");
    let load = |name: &str| {
        let path = folder.0.join(name);
        std::fs::write(&path, page(&[], "")).unwrap();
        Workbook::of(&Design::load(&path).unwrap()).map(|workbook| workbook.tabs[0].command.clone())
    };
    let tab = |command: &str| format!("{{\"tabs\": [{{\"commands\": [\"{command}\"]}}]}}");
    std::fs::write(folder.0.join("a.wbk"), tab(".op")).unwrap();
    std::fs::write(folder.0.join("other.wbk"), tab(".tran 1u 1m")).unwrap();
    let project = "{\"schematic\": {\"ngspice\": {\"workbook_filename\": \"other.wbk\"}}}";
    std::fs::write(folder.0.join("b.kicad_pro"), project).unwrap();
    assert_eq!(load("a.kicad_sch").as_deref(), Some(".op"));
    assert_eq!(load("b.kicad_sch").as_deref(), Some(".tran 1u 1m"));
    assert_eq!(load("c.kicad_sch"), None);
}

fn asked(page: &str, ask: &Ask) -> Result<Found, String> {
    let folder = Folder::new(&format!("ask-{:x}", page.len() * 31 + format!("{ask:?}").len()));
    let path = folder.0.join("t.kicad_sch");
    std::fs::write(&path, page).unwrap();
    let design = Design::load(&path).unwrap();
    let volts = |name: &str| (name == "+5V").then_some(5.0);
    Found::of(&design, &Nets::new(&design), ask, &[], volts, &|_| true)
}

/// Two resistors and a capacitor on a supply that has only a name.
fn divider() -> String {
    let parts: [Part; 3] = [
        ("R1", &[("Value", "10k")], &["+5V", "MID"]),
        ("R2", &[("Value", "10k 5%")], &["MID", "GND"]),
        ("C1", &[("Value", "100n")], &["MID", "GND"]),
    ];
    page(&parts, "")
}

#[test]
fn a_supply_is_known_by_its_name() {
    let found = asked(&divider(), &Ask::default()).unwrap();
    assert_eq!((found.view, found.fed.as_slice()), (View::Rest, &[("+5V".to_owned(), 5.0)][..]));
    let (volts, unit) = found.at_rest("V(MID)").unwrap();
    assert!((volts - 2.5).abs() < 1e-6 && unit == Unit::VOLT, "{volts}");
    // The supply is known, so it is not what one looks at first.
    assert_eq!(found.signals, ["V(MID)"]);
}

#[test]
fn a_signal_is_put_in_and_the_time_fits_it() {
    let drive = Drive { net: "MID".to_owned(), volts: 1.0, hertz: 1000.0 };
    let ask = Ask { drive: Some(drive), ..Ask::default() };
    let found = asked(&divider(), &ask).unwrap();
    assert_eq!(found.view, View::Time);
    assert!((found.long - 5e-3).abs() < 1e-9, "{}", found.long);
    let Samples::Real(v) = &found.curve("V(MID)").unwrap().samples else { panic!() };
    let most = v.iter().copied().fold(0.0, f64::max);
    assert!((most - 1.0).abs() < 0.01, "{most}");
}

#[test]
fn each_view_chooses_what_fits() {
    let sweep = |also| Ask { view: Some(View::Sweep), also, ..Ask::default() };
    let found = asked(&divider(), &sweep(Also::Values("R2".to_owned(), "10k 30k".to_owned()))).unwrap();
    assert_eq!((found.sweep.as_deref(), found.ends), (Some("R1"), [1e3, 20e3]));
    let last = |r: &ecad_simulate::Record| r.curve("V(MID)").unwrap().at(&r.axis, 10e3).unwrap();
    let all: Vec<f64> = found.runs.cases.iter().map(|c| last(&c.1)).collect();
    assert!((all[0] - 2.5).abs() < 1e-4 && (all[1] - 3.75).abs() < 1e-4, "{all:?}");

    let rest = Ask { also: Also::Spread, ..Ask::default() };
    let found = asked(&divider(), &rest).unwrap();
    let range = &found.ranges[0][0];
    assert!(range.least < 2.45 && range.most > 2.55 && range.matters[0].name == "R2", "{range:?}");

    // No source is there for a small signal, and that is said.
    let ask = Ask { view: Some(View::Frequencies), ..Ask::default() };
    assert!(asked(&divider(), &ask).unwrap_err().contains("Put a signal in"));
    let ask = Ask { sweep: Some("C1".to_owned()), view: Some(View::Sweep), ..Ask::default() };
    assert!(asked(&divider(), &ask).unwrap_err().contains("can't be swept"));
}

/// A page with symbols as KiCad's libraries have them: the name of the symbol, its description, the units with
/// their pins (name, kind), then the parts with their value and the nets of their pins.
type Kind<'a> = (&'a str, &'a str, &'a [&'a [(&'a str, &'a str)]]);

fn usual_page(parts: &[(&str, &str, Kind, &[&str])], sources: &str) -> String {
    let (mut library, mut symbols) = (String::new(), String::new());
    for (i, (reference, value, (name, about, units), nets)) in parts.iter().enumerate() {
        let (mut bodies, mut k) = (String::new(), 0);
        let short = name.rsplit(':').next().unwrap();
        for (u, unit) in units.iter().enumerate() {
            let (x, u) = (25.4 * (i + 1) as f64, u + 1);
            let y = 40.0 * u as f64;
            let mut pins = String::new();
            for (n, (pin, kind)) in unit.iter().enumerate() {
                let down = 2.54 * n as f64;
                k += 1;
                let _ = write!(pins, "(pin {kind} line (at 0 -{down} 0) (length 1.27) (name \"{pin}\") (number \"{k}\"))");
                let _ = write!(symbols, "(global_label \"{}\" (shape input) (at {x} {} 0))", nets[k - 1], y + down);
            }
            let _ = write!(bodies, "(symbol \"{short}_{u}_1\" {pins})");
            let _ = write!(
                symbols,
                "(symbol (lib_id \"{name}\") (at {x} {y} 0) (unit {u}) (exclude_from_sim no) (in_bom yes)
                 (on_board yes) (uuid \"{i:08}-0000-0000-0000-00000000000{u}\")
                 (property \"Reference\" \"{reference}\" (at 0 0 0)) (property \"Value\" \"{value}\" (at 0 0 0))
                 (instances (project \"t\" (path \"/a\" (reference \"{reference}\") (unit {u})))))"
            );
        }
        let about = format!("(property \"Description\" \"{about}\" (at 0 0 0))");
        let _ = write!(library, "(symbol \"{name}\" {about} {bodies})");
    }
    format!(
        "(kicad_sch (version 20250114) (generator \"eeschema\") (uuid \"a\") (paper \"A4\")
         (lib_symbols {library}) {symbols} (text \"{sources}\" (exclude_from_sim no) (at 10 10 0))
         (sheet_instances (path \"/\" (page \"1\"))))"
    )
}

#[test]
fn common_parts_need_no_model() {
    let folder = Folder::new("usual");
    let p = "passive";
    let diode: &[(&str, &str)] = &[("K", p), ("A", p)];
    let half: &[(&str, &str)] = &[("~", "output"), ("-", "input"), ("+", "input")];
    let resistor: Kind = ("Device:R", "Resistor", &[&[("~", p), ("~", p)]]);
    let parts = [
        ("R1", "1k", resistor, &["vcc", "a"][..]),
        ("D1", "LED", ("Device:LED", "Light emitting diode", &[diode][..]), &["GND", "a"]),
        ("R2", "1k", resistor, &["vcc", "z"]),
        ("D2", "BZX84C5V1", ("Device:D_Zener", "Zener diode", &[diode]), &["z", "GND"]),
        ("Q1", "BC547", ("Transistor_BJT:BC547", "NPN Transistor", &[&[("C", p), ("B", "input"), ("E", p)]]), &["c", "b", "GND"]),
        ("R3", "100k", resistor, &["z", "b"]),
        ("R4", "10k", resistor, &["vcc", "c"]),
        ("Q2", "BSS84", ("Transistor_FET:BSS84", "P-Channel MOSFET", &[&[("G", "input"), ("S", p), ("D", p)]]), &["c", "vcc", "d"]),
        ("R5", "10k", resistor, &["d", "GND"]),
        // The second half follows the first, which has a gain of 3.
        (
            "U1",
            "LM358",
            ("Amplifier_Operational:LM358", "Dual Operational Amplifiers", &[half, half, &[("V-", "power_in"), ("V+", "power_in")]]),
            &["o", "f", "two", "p", "p", "o", "GND", "vcc"],
        ),
        ("R6", "20k", resistor, &["o", "f"]),
        ("R7", "10k", resistor, &["f", "GND"]),
        (
            "U2",
            "LM7805_TO220",
            ("Regulator_Linear:LM7805_TO220", "Positive Linear Regulator, Fixed Output 5V", &[&[("VI", "power_in"), ("GND", "power_in"), ("VO", "power_out")]]),
            &["vcc", "GND", "five"],
        ),
        ("R8", "1k", resistor, &["five", "GND"]),
        ("U3", "LM393", ("Comparator:LM393", "Comparator", &[&[("~", "open_collector"), ("-", "input"), ("+", "input"), ("V+", "power_in"), ("V-", "power_in")]]), &["q", "z", "two", "vcc", "GND"]),
        ("R9", "10k", resistor, &["five", "q"]),
        ("J1", "Conn", ("Connector:Conn_01x02", "Connector", &[&[("Pin_1", p), ("Pin_2", p)]]), &["vcc", "GND"]),
    ];
    let page = usual_page(&parts, ".op\\nV1 vcc 0 12\\nV2 two 0 2");
    let path = folder.0.join("t.kicad_sch");
    std::fs::write(&path, page).unwrap();
    let design = Design::load(&path).unwrap();
    let (nets, sources) = (Nets::new(&design), Sources::of(&design));
    let without = Circuit::new(&design, &nets, &sources);
    assert!(without.usual.is_empty() && without.items.iter().all(|i| i.reference.starts_with('R')));

    let circuit = Circuit::with_usual(&design, &nets, &sources);
    let problems: Vec<&str> = circuit.problems.iter().map(|p| p.text.as_str()).collect();
    assert_eq!(problems, ["J1: it has no simulation model"]);
    let mut usual: Vec<&str> = circuit.usual.iter().map(|(i, _)| design.parts[*i].reference.as_str()).collect();
    usual.sort_unstable();
    assert_eq!(usual, ["D1", "D2", "Q1", "Q2", "U1", "U2", "U3"]);

    let study = Study::new(&circuit, &sources, Some(".op")).unwrap();
    let rest = study.run(".op", &study.signals(".op").unwrap(), &mut |_| true).unwrap();
    let at = |net: &str| match &rest.curve(&format!("V({net})")).unwrap().samples {
        ecad_sim::Samples::Real(v) => v[0],
        ecad_sim::Samples::Complex(_) => panic!("not a voltage"),
    };
    let about = |net: &str, volts: f64, near: f64| {
        assert!((at(net) - volts).abs() < near, "{net} is at {}, not {volts}", at(net));
    };
    about("a", 1.9, 0.1);
    about("z", 5.1, 0.1);
    // The transistor is on, which turns the other one on.
    about("c", 0.1, 0.1);
    about("d", 12.0, 0.05);
    about("p", 6.0, 0.01);
    about("five", 5.0, 0.01);
    // 2 V is less than the 5.1 V of the diode, so the comparator pulls down.
    about("q", 0.0, 0.05);
}
