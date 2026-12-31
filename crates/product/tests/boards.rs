//! Made-up boards with one mistake each, and some with none.

use ecad_product::*;
use ecad_roles::NetKind;
use ecad_schematic::PinKind;
use std::sync::Arc;

const PH4: &str = "Connector_JST:JST_PH_B4B-PH-K_1x04_P2.00mm_Vertical";
const PH2: &str = "Connector_JST:JST_PH_B2B-PH-K_1x02_P2.00mm_Vertical";
const HEADER: &str = "Connector_PinHeader_2.54mm:PinHeader_2x03_P2.54mm_Vertical";
const SOCKET: &str = "Connector_PinSocket_2.54mm:PinSocket_2x03_P2.54mm_Vertical";

#[derive(Default)]
struct Make(Member);

impl Make {
    fn part(mut self, reference: &str, footprint: &str, sort: Sort, value: &str, pins: &[(&str, Option<PinKind>, &str)]) -> Make {
        let part = self.0.parts.len();
        let pins = pins.iter().enumerate().map(|(i, (name, kind, net))| {
            let at = (!net.is_empty()).then(|| {
                let at = self.0.nets.iter().position(|n| n.name == *net).unwrap_or_else(|| {
                    let kind = NetKind::of_name(net).unwrap_or(NetKind::Signal);
                    self.0.nets.push(Net { name: (*net).into(), kind, volts: ecad_intent::volts(net), amps: None, pins: vec![] });
                    self.0.nets.len() - 1
                });
                self.0.nets[at].pins.push((part, i));
                at
            });
            Pin { number: (i + 1).to_string(), name: (*name).into(), kind: *kind, net: at }
        });
        let pins = pins.collect();
        self.0.parts.push(Part { reference: reference.into(), value: value.into(), footprint: footprint.into(), symbol: String::new(), sort, pins, stands: None });
        self
    }

    fn plug(self, reference: &str, footprint: &str, nets: &[&str]) -> Make {
        let pins: Vec<_> = nets.iter().map(|n| ("", Some(PinKind::Passive), *n)).collect();
        self.part(reference, footprint, Sort::Plug, "", &pins)
    }

    fn chip(self, reference: &str, pins: &[(&str, PinKind, &str)]) -> Make {
        let pins: Vec<_> = pins.iter().map(|p| (p.0, Some(p.1), p.2)).collect();
        self.part(reference, "Package_SO:SOIC-8", Sort::Chip, reference, &pins)
    }

    fn resistor(self, reference: &str, value: &str, nets: [&str; 2]) -> Make {
        self.part(reference, "", Sort::Resistor, value, &nets.map(|n| ("", Some(PinKind::Passive), n)))
    }

    fn amps(mut self, net: &str, amps: f64) -> Make {
        self.0.nets.iter_mut().find(|n| n.name == net).unwrap().amps = Some(amps);
        self
    }

    /// Puts a plug with two rows on the board, numbered to and fro as a pin header is, or as its socket.
    fn stands(mut self, reference: &str, is_socket: bool) -> Make {
        let part = self.0.parts.iter_mut().find(|p| p.reference == reference).unwrap();
        let pads = (0..part.pins.len()).map(|i| {
            let x = 2.54 * (i % 2) as f64;
            Pad { number: (i + 1).to_string(), at: [if is_socket { -x } else { x }, -2.54 * (i / 2) as f64], is_through: true }
        });
        part.stands = Some(Stands { at: [0.0; 2], degrees: 0.0, is_behind: false, pads: pads.collect() });
        self
    }
}

fn product(boards: &[&str], links: Vec<Link>) -> Product {
    let mut p = Product::new("test");
    for b in boards {
        p.add("/x/t.ecad_product".as_ref(), format!("/x/{b}.kicad_pro").as_ref(), None);
    }
    p.links = links;
    p
}

fn cable(a: &str, b: &str) -> Link {
    Link::new(End::parse(a).unwrap(), End::parse(b).unwrap(), By::Cable(Cable::default()))
}

fn plugged(a: &str, b: &str) -> Link {
    Link::new(End::parse(a).unwrap(), End::parse(b).unwrap(), By::Plugged)
}

fn look(p: &Product, boards: Vec<Make>) -> Vec<Finding> {
    judge(&Whole::new(p, boards.into_iter().map(|b| Some(Arc::new(b.0))).collect()))
}

fn kinds(all: &[Finding]) -> Vec<&str> {
    all.iter().map(|f| f.kind).collect()
}

use PinKind::*;

fn main_board(nets: &[&str; 4]) -> Make {
    Make::default()
        .plug("J1", PH4, nets)
        .plug("J9", "Connector_USB:USB_C_Receptacle", &["VBUS", "GND"])
        .chip("U2", &[("IN", PowerIn, "VBUS"), ("OUT", PowerOut, "+3V3"), ("GND", PowerIn, "GND")])
        .chip("U1", &[("VDD", PowerIn, "+3V3"), ("GND", PowerIn, "GND"), ("PB7", Bidirectional, "SDA"), ("PB6", Bidirectional, "SCL")])
        .resistor("R1", "4.7k", ["SDA", "+3V3"])
        .resistor("R2", "4.7k", ["SCL", "+3V3"])
}

fn sensor(nets: &[&str; 4]) -> Make {
    Make::default().plug("J1", PH4, nets).chip("U1", &[("VDD", PowerIn, "+3V3"), ("GND", PowerIn, "GND"), ("SDA", Bidirectional, "SDA"), ("SCL", Input, "SCL")])
}

const RIGHT: [&str; 4] = ["GND", "+3V3", "SDA", "SCL"];

#[test]
fn nothing_wrong_is_silent() {
    let p = product(&["Main", "Sensor"], vec![cable("Main.J1", "Sensor.J1")]);
    let found = look(&p, vec![main_board(&RIGHT), sensor(&RIGHT)]);
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn swapped_lines_are_crossed_by_the_cable() {
    let mut p = product(&["Main", "Sensor"], vec![cable("Main.J1", "Sensor.J1")]);
    let other = ["GND", "+3V3", "SCL", "SDA"];
    let found = look(&p, vec![main_board(&RIGHT), sensor(&other)]);
    assert_eq!(found[0].kind, "swapped", "{found:#?}");
    assert_eq!(found[0].says, "Lines are swapped: SDA meets SCL and SCL meets SDA.");
    let Some(Fix::Pins(pins)) = &found[0].fix else { panic!("{found:#?}") };
    p.links[0].pins = Some(pins.clone());
    let found = look(&p, vec![main_board(&RIGHT), sensor(&other)]);
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn a_short_is_the_worst() {
    let mut p = product(&["Main", "Sensor"], vec![cable("Main.J1", "Sensor.J1")]);
    let other = ["+3V3", "GND", "SDA", "SCL"];
    let found = look(&p, vec![main_board(&RIGHT), sensor(&other)]);
    assert_eq!(found[0].kind, "short");
    assert!(found[0].says.starts_with("GND of Main lies on +3V3 of Sensor"), "{}", found[0].says);
    // Said to be fine, it stays, but marked, and still is when it is read again.
    p.accepted.push(found[0].key.clone());
    let again = look(&p, vec![main_board(&RIGHT), sensor(&other)]);
    assert_eq!(again.iter().filter(|f| f.is_accepted).count(), 1);
    // Plugged, there is no cable that could cross them.
    p.links[0].by = By::Plugged;
    assert!(look(&p, vec![main_board(&RIGHT), sensor(&other)]).iter().all(|f| f.fix.is_none()));
}

#[test]
fn voltages_and_what_nothing_feeds() {
    let p = product(&["Main", "Motor"], vec![cable("Main.J1", "Motor.J1")]);
    let motor = |supply| Make::default().plug("J1", PH4, &["GND", supply, "SDA", "SCL"]).chip("U1", &[("VDD", PowerIn, supply), ("GND", PowerIn, "GND")]);
    let found = look(&p, vec![main_board(&RIGHT), motor("+5V")]);
    assert_eq!(found[0].kind, "other-voltage", "{found:#?}");
    let without = Make::default().plug("J1", PH4, &["GND", "+5V", "SDA", "SCL"]);
    let found = look(&p, vec![without, motor("+5V")]);
    assert_eq!(kinds(&found), ["unfed"], "{found:#?}");
}

#[test]
fn boards_without_common_ground() {
    let p = product(&["Main", "Sensor"], vec![cable("Main.J1", "Sensor.J1")]);
    let found = look(&p, vec![main_board(&["", "+3V3", "SDA", "SCL"]), sensor(&RIGHT)]);
    assert!(kinds(&found).contains(&"no-ground"), "{found:#?}");
}

#[test]
fn two_that_send() {
    let p = product(&["Main", "Radio"], vec![cable("Main.J1", "Radio.J1")]);
    let board = |tx: &str, rx: &str, first: &str, second: &str| {
        Make::default().plug("J1", PH4, &["GND", "+3V3", first, second]).plug("J2", PH2, &["+3V3", "GND"]).chip("U1", &[("TXD", Output, tx), ("RXD", Input, rx)])
    };
    let found = look(&p, vec![board("TX", "RX", "TX", "RX"), board("TX", "RX", "TX", "RX")]);
    assert_eq!(found[0].kind, "both-send", "{found:#?}");
    assert_eq!(found[0].fix, Some(Fix::Pins([["1", "1"], ["2", "2"], ["3", "4"], ["4", "3"]].map(|p| p.map(String::from)).to_vec())));
    let found = look(&p, vec![board("TX", "RX", "TX", "RX"), board("TX", "RX", "RX", "TX")]);
    assert!(found.is_empty(), "{found:#?}");
    // One name for the line on both boards is right, whoever it is named after.
    let found = look(&p, vec![board("GPS_RX", "GPS_TX", "GPS_TX", "GPS_RX"), board("GPS_TX", "GPS_RX", "GPS_TX", "GPS_RX")]);
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn pull_ups_of_all_boards_count() {
    let p = product(&["Main", "Sensor"], vec![cable("Main.J1", "Sensor.J1")]);
    let strong = |value: &str| sensor(&RIGHT).resistor("R1", value, ["SDA", "+3V3"]).resistor("R2", value, ["SCL", "+3V3"]);
    assert!(look(&p, vec![main_board(&RIGHT), strong("4k7")]).is_empty());
    assert_eq!(kinds(&look(&p, vec![main_board(&RIGHT), strong("1k")])), ["strong-pull-up"; 2]);
    let none = look(&p, vec![sensor(&RIGHT).plug("J2", PH2, &["+3V3", "GND"]), sensor(&RIGHT)]);
    assert_eq!(kinds(&none), ["no-pull-up"; 2], "{none:#?}");
}

#[test]
fn a_header_on_both_boards_swaps_the_rows() {
    let nets = ["+5V", "GND", "SDA", "SCL", "IO1", "GND"];
    let p = product(&["Main", "Hat"], vec![plugged("Main.J1", "Hat.J1")]);
    let board = |footprint, is_socket| Make::default().plug("J1", footprint, &nets).plug("J2", PH2, &["+5V", "GND"]).stands("J1", is_socket);
    let found = look(&p, vec![board(HEADER, false), board(SOCKET, true)]);
    assert_eq!(kinds(&found), ["wrong-way-round"], "{found:#?}");
    let found = look(&p, vec![board(HEADER, false), board(HEADER, false)]);
    assert!(kinds(&found).contains(&"same-half"), "{found:#?}");
    // A socket drawn like a header: with the usual pins one could solder it to the other side.
    let found = look(&p, vec![board(HEADER, false), board(SOCKET, false)]);
    assert!(kinds(&found).contains(&"other-side"), "{found:#?}");
}

#[test]
fn cables_carry_what_flows() {
    let motor = |amps| {
        let main = Make::default().plug("J1", PH2, &["+5V", "GND"]).plug("J2", PH2, &["+5V", "GND"]).amps("+5V", amps);
        (main, Make::default().plug("J1", PH2, &["+5V", "GND"]).chip("U1", &[("V", PowerIn, "+5V"), ("G", PowerIn, "GND")]))
    };
    let mut p = product(&["Main", "Motor"], vec![cable("Main.J1", "Motor.J1")]);
    let (a, b) = motor(1.5);
    let whole = Whole::new(&p, vec![Some(Arc::new(a.0)), Some(Arc::new(b.0))]);
    let made = cables::cables(&whole);
    assert_eq!(made[0].wire_mm2, Some(0.22));
    let orders = cables::orders(&made);
    assert_eq!((orders[0].number.as_str(), orders[0].count), ("PHR-2", 2));
    assert_eq!((orders[1].number.as_str(), orders[1].count), ("SPH-002T-P0.5S", 4));
    assert!(cables::wires_csv(&whole, &made).contains("W1,Main.J1,1,+5V,Motor.J1,1,+5V,0.22,200"));
    assert!(judge(&whole).is_empty(), "{:#?}", judge(&whole));
    let (a, b) = motor(4.0);
    assert!(kinds(&look(&p, vec![a, b])).contains(&"weak-plug"));
    p.links[0].by = By::Cable(Cable { length_mm: 200.0, wire_mm2: Some(0.08) });
    let (a, b) = motor(1.5);
    let found = look(&p, vec![a, b]);
    assert_eq!((found[0].kind, found[0].fix.clone()), ("thin-wires", Some(Fix::Wire(0.22))), "{found:#?}");
    p.links[0].by = By::Cable(Cable { length_mm: 200.0, wire_mm2: Some(1.5) });
    let (a, b) = motor(1.5);
    assert_eq!(kinds(&look(&p, vec![a, b])), ["wire-size"]);
}

#[test]
fn plugs_that_belong_together_are_found() {
    let p = product(&["Main", "Sensor", "Other"], vec![]);
    let boards = [main_board(&RIGHT).plug("J2", PH4, &["GND", "+3V3", "TX", "RX"]), sensor(&RIGHT), Make::default().plug("J1", PH2, &["A", "B"])];
    let members = boards.into_iter().map(|b| Some(Arc::new(b.0))).collect();
    let found = suggest(&Whole::new(&p, members));
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0].link.title(), "Main.J1 – Sensor.J1");
    assert!(found[0].is_sure && found[0].link.cable().is_some());
}

#[test]
fn what_is_gone_is_told() {
    let p = product(&["Main", "Sensor"], vec![cable("Main.J1", "Sensor.J7")]);
    let found = look(&p, vec![main_board(&RIGHT), sensor(&RIGHT)]);
    assert_eq!(found[0].says, "Main.J1 – Sensor.J7 joins nothing: Sensor has no J7");
}
