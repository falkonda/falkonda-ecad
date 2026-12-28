//! Ready boards with a processor that sit on another board: an Arduino Nano, a Raspberry Pi Pico, a Blue Pill.
//! They have a regulator, a USB socket and a lamp of their own.
//!
//! What is on them is from the drawings that their makers publish, and what their lamps for power and their
//! chips for USB take is usual for them.

use crate::element::{Curve, Does, End};
use crate::figures::{Loss, USUAL};
use crate::input::Input;
use crate::stand::Builder;
use crate::view::{Rails, View};
use crate::{Grade, amps, three};
use ecad_board::NetId;
use ecad_mcu::{Chip, Leg};
use ecad_roles::{Kind, NetKind, PadRef};

/// How power goes from one of its supplies to another.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Way {
    /// By a Schottky diode.
    Diode,
    /// By a transistor that hardly resists, or by a wire.
    Wire,
    /// So many volts, and what it needs on top.
    Linear(f64, f64),
    /// So many volts, also from less.
    Coil(f64),
}

/// A lamp that the program switches.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Lamp {
    /// The pin of the processor.
    pub pin: usize,
    pub colour: [u8; 3],
    volts: f64,
    ohms: f64,
    /// Whether it shines while the pin is low.
    is_low: bool,
}

const fn lamp(pin: usize, colour: [u8; 3], volts: f64, ohms: f64, is_low: bool) -> Lamp {
    Lamp { pin, colour, volts, ohms, is_low }
}

const RED: [u8; 3] = [255, 50, 40];
const GREEN: [u8; 3] = [60, 255, 90];
const BLUE: [u8; 3] = [60, 110, 255];
const AMBER: [u8; 3] = [255, 150, 40];

#[derive(Debug)]
pub(crate) struct Ready {
    /// What it is called, without anything between the letters and digits.
    names: &'static [&'static str],
    /// Its processor, as [`Chip::of`] knows it, and the clock that it has.
    chip: &'static str,
    quartz: f64,
    /// Its supplies, by the names of their pins.
    rails: &'static [&'static [&'static str]],
    ways: &'static [(usize, usize, Way)],
    /// The supply that comes from its USB socket.
    usb: Option<usize>,
    /// That of its processor, with what it takes, normally and at most.
    core: (usize, f64, f64),
    /// What else is always on, as ohms at a supply.
    rest: Option<(usize, f64)>,
    /// The most that others may take from its regulator, in amperes.
    gives: f64,
    pub lamps: &'static [Lamp],
    /// The pin of the processor behind a name on the board, where that is another one.
    pins: &'static [(&'static str, &'static str)],
    /// The names by the numbers of the pads, if those are all that is known.
    numbers: &'static [&'static str],
    /// What of it isn't simulated.
    pub lacks: &'static str,
}

const VOLTS_5: &[&str] = &["5V", "+5V", "VCC"];
const VOLTS_3: &[&str] = &["3V3", "+3V3", "3.3V", "+3.3V", "3V3_OUT", "3V3(OUT)", "3V3OUT"];
const FROM_USB: &[&str] = &["VBUS", "VUSB", "USB"];

const ARDUINO: &[(&str, &str)] = &[
    ("D0", "PD0"), ("D1", "PD1"), ("RX0", "PD0"), ("TX1", "PD1"), ("D2", "PD2"), ("D3", "PD3"), ("D4", "PD4"),
    ("D5", "PD5"), ("D6", "PD6"), ("D7", "PD7"), ("D8", "PB0"), ("D9", "PB1"), ("D10", "PB2"), ("D11", "PB3"),
    ("D12", "PB4"), ("D13", "PB5"), ("A0", "PC0"), ("A1", "PC1"), ("A2", "PC2"), ("A3", "PC3"), ("A4", "PC4"),
    ("A5", "PC5"), ("A6", "ADC6"), ("A7", "ADC7"), ("RST", "PC6"), ("RESET", "PC6"),
];

const ALL: &[Ready] = &[
    Ready {
        names: &["ARDUINONANOV2", "ARDUINONANOV3", "ARDUINONANO", "NANOV3"],
        chip: "ATMEGA328P",
        quartz: 16e6,
        rails: &[&["VIN"], VOLTS_5, VOLTS_3, FROM_USB],
        ways: &[(3, 1, Way::Diode), (0, 1, Way::Linear(5.0, 1.1)), (1, 2, Way::Linear(3.3, 0.3))],
        usb: Some(3),
        core: (1, 0.012, 0.02),
        rest: Some((1, 620.0)),
        gives: 0.5,
        lamps: &[lamp(5, AMBER, 1.9, 1000.0, false)],
        pins: ARDUINO,
        numbers: &[
            "D1", "D0", "RESET", "GND", "D2", "D3", "D4", "D5", "D6", "D7", "D8", "D9", "D10", "D11", "D12", "D13",
            "3V3", "AREF", "A0", "A1", "A2", "A3", "A4", "A5", "A6", "A7", "+5V", "RESET", "GND", "VIN",
        ],
        lacks: "",
    },
    Ready {
        names: &["ARDUINOUNOR3", "ARDUINOUNOR2", "ARDUINOUNO"],
        chip: "ATMEGA328P",
        quartz: 16e6,
        rails: &[&["VIN"], VOLTS_5, VOLTS_3, FROM_USB],
        ways: &[(3, 1, Way::Wire), (0, 1, Way::Linear(5.0, 1.1)), (1, 2, Way::Linear(3.3, 0.3))],
        usb: Some(3),
        core: (1, 0.012, 0.02),
        rest: Some((1, 140.0)),
        gives: 0.8,
        lamps: &[lamp(5, AMBER, 1.9, 1000.0, false)],
        pins: ARDUINO,
        numbers: &[
            "NC", "IOREF", "RESET", "3V3", "+5V", "GND", "GND", "VIN", "A0", "A1", "A2", "A3", "A4", "A5", "D0", "D1",
            "D2", "D3", "D4", "D5", "D6", "D7", "D8", "D9", "D10", "D11", "D12", "D13", "GND", "AREF", "A4", "A5",
        ],
        lacks: "",
    },
    Ready {
        names: &["ARDUINOPROMINI", "PROMINI"],
        chip: "ATMEGA328P",
        quartz: 16e6,
        rails: &[&["RAW", "VIN"], VOLTS_5],
        ways: &[(0, 1, Way::Linear(5.0, 0.3))],
        usb: None,
        core: (1, 0.012, 0.02),
        rest: Some((1, 1500.0)),
        gives: 0.15,
        lamps: &[lamp(5, GREEN, 2.0, 1000.0, false)],
        pins: ARDUINO,
        numbers: &[],
        lacks: "",
    },
    Ready {
        names: &["RASPBERRYPIPICOW", "RPIPICOW", "PICOW"],
        chip: "RP2040",
        quartz: 12e6,
        rails: &[FROM_USB, &["VSYS"], VOLTS_3],
        ways: &[(0, 1, Way::Diode), (1, 2, Way::Coil(3.3))],
        usb: Some(0),
        core: (2, 0.025, 0.1),
        rest: None,
        gives: 0.3,
        // Its lamp hangs on the chip for Wi-Fi.
        lamps: &[],
        lacks: "its Wi-Fi and the lamp behind that aren't simulated",
        pins: &[],
        numbers: &[],
    },
    Ready {
        names: &["RASPBERRYPIPICO", "RPIPICO", "PICO"],
        chip: "RP2040",
        quartz: 12e6,
        rails: &[FROM_USB, &["VSYS"], VOLTS_3],
        ways: &[(0, 1, Way::Diode), (1, 2, Way::Coil(3.3))],
        usb: Some(0),
        core: (2, 0.025, 0.1),
        rest: None,
        gives: 0.3,
        lamps: &[lamp(25, GREEN, 2.0, 470.0, false)],
        pins: &[],
        numbers: &[],
        lacks: "",
    },
    Ready {
        names: &["XIAORP2040"],
        chip: "RP2040",
        quartz: 12e6,
        rails: &[&["5V", "+5V", "VBUS", "VCC"], VOLTS_3],
        ways: &[(0, 1, Way::Linear(3.3, 0.3))],
        usb: Some(0),
        core: (1, 0.025, 0.1),
        rest: None,
        gives: 0.5,
        lamps: &[
            lamp(17, RED, 2.0, 1000.0, true),
            lamp(16, GREEN, 2.8, 1000.0, true),
            lamp(25, BLUE, 2.8, 1000.0, true),
        ],
        pins: &[
            ("D0", "GPIO26"), ("D1", "GPIO27"), ("D2", "GPIO28"), ("D3", "GPIO29"), ("D4", "GPIO6"),
            ("D5", "GPIO7"), ("D6", "GPIO0"), ("D7", "GPIO1"), ("D8", "GPIO2"), ("D9", "GPIO4"),
            ("D10", "GPIO3"),
        ],
        numbers: &[],
        lacks: "",
    },
    Ready {
        names: &["BLUEPILL"],
        chip: "STM32F103C8T6",
        quartz: 8e6,
        rails: &[VOLTS_5, VOLTS_3],
        ways: &[(0, 1, Way::Linear(3.3, 0.25))],
        usb: Some(0),
        core: (1, 0.03, 0.05),
        rest: Some((1, 1500.0)),
        gives: 0.3,
        lamps: &[lamp(45, GREEN, 2.0, 510.0, true)],
        pins: &[("R", "NRST"), ("RST", "NRST"), ("RESET", "NRST"), ("RES", "NRST")],
        numbers: &[],
        lacks: "",
    },
];

/// The ready board that a part is, by its names in capitals.
pub(crate) fn of_name(names: &str) -> Option<&'static Ready> {
    let bare = |w: &str| w.chars().filter(char::is_ascii_alphanumeric).collect::<String>();
    names.split_whitespace().map(bare).find_map(|word| {
        ALL.iter().find(|r| {
            r.names.iter().any(|name| {
                // What stands behind says how it is built, or that it is quite another one.
                let Some(rest) = word.find(name).map(|k| &word[k + name.len()..]) else { return false };
                let is_whole = name.len() > 5 || word.starts_with(name);
                is_whole && ["", "X", "3X", "0", "W", "H", "WH", "V3", "V30", "SMD", "DIP", "COMMON", "DEBUG", "WDEBUG", "EXTENSIVE", "WEXTENSIVE", "BOARD", "MODULE", "SOCKET", "STM32F103C", "STM32F103C8", "STM32F103C8T6", "STM32"].contains(&rest)
                    || is_whole && rest.starts_with("COMMON")
            })
        })
    })
}

impl Ready {
    pub fn chip(&self) -> Option<Chip> {
        Chip::of(self.chip)
    }

    pub fn quartz(&self) -> f64 {
        self.quartz
    }

    /// The pin of the processor at a pad with this name.
    pub fn leg(&self, name: &str, number: &str) -> Option<Leg> {
        let chip = self.chip()?;
        let by_number = || self.numbers.get(number.parse::<usize>().ok()?.checked_sub(1)?).copied();
        let name = if name.is_empty() { by_number()? } else { name };
        if self.rails.iter().any(|r| r.contains(&name)) {
            return None;
        }
        let words = || name.split(['/', '_', ' ', '(', ')']).filter(|w| !w.is_empty());
        let own = words().find_map(|w| self.pins.iter().find(|p| p.0 == w));
        if let Some((_, pin)) = own {
            return chip.leg(pin);
        }
        // `B12` is what is printed for PB12.
        let port = words().find_map(|w| {
            let is_port = matches!(chip, Chip::Stm32(_)) && w.starts_with(['A', 'B', 'C']);
            let is_one = is_port && (2..=3).contains(&w.len()) && w[1..].bytes().all(|b| b.is_ascii_digit());
            is_one.then(|| chip.leg(&format!("P{w}")))?
        });
        port.or_else(|| chip.leg(name))
    }
}

/// So many supplies at most. What is inside has its places behind them.
const LAMPS: u8 = 8;

/// The node between a lamp and its resistor, and that at a pin that doesn't come out.
pub(crate) fn inside(part: u32, lamp: usize) -> [End; 2] {
    let k = LAMPS + 2 * lamp as u8;
    [End::Inside(part, k), End::Inside(part, k + 1)]
}

impl View<'_> {
    /// A processor whose program can be run here, also that of a ready board.
    pub(crate) fn processor(&self, part: u32) -> Option<Chip> {
        self.ready(part).map_or_else(|| Chip::of(&self.names(part)), Ready::chip)
    }

    /// The pin of a processor at a pad, by its name or else its number.
    pub(crate) fn leg(&self, chip: Chip, r: PadRef, count: usize) -> Option<Leg> {
        let number = &self.roles.pad(r).number;
        let by_number = || chip.numbered(number.parse().ok()?, count);
        let own = self.ready(r.part).and_then(|own| own.leg(&self.pin(r), number));
        own.or_else(|| chip.leg(&self.pin(r))).or_else(by_number)
    }

    pub(crate) fn ready(&self, part: u32) -> Option<&'static Ready> {
        // Sockets for it are called so as well, but have no chip.
        of_name(&self.names(part)).filter(|_| self.by_number(part).len() >= 11)
    }

    /// The pads of a ready board where a pin of its processor comes out, the best one first.
    pub(crate) fn ready_pad(&self, part: u32, own: &Ready, pin: usize) -> Option<PadRef> {
        let is_it = |r: &PadRef| own.leg(&self.pin(*r), &self.roles.pad(*r).number) == Some(Leg::Pin(pin));
        self.by_number(part).into_iter().find(is_it)
    }

    fn ready_rail(&self, part: u32, own: &Ready, rail: usize) -> End {
        let is_it = |r: &PadRef| {
            let name = self.pin(*r);
            let number = self.roles.pad(*r).number.parse::<usize>().ok();
            let by_number = number.and_then(|n| own.numbers.get(n.checked_sub(1)?)).copied();
            let name = if name.is_empty() { by_number.unwrap_or("") } else { &name };
            own.rails[rail].contains(&name) && self.net(*r) != NetId::NONE && self.kind(*r) != NetKind::Ground
        };
        self.by_number(part).into_iter().find(is_it).map_or(End::Inside(part, rail as u8), End::Pad)
    }
}

/// Whether nothing but supplies goes through a connector, so that power comes in there and doesn't go out to a
/// sensor.
fn is_entry(v: &View, part: u32) -> bool {
    v.is_entry(part)
        && v.pads(part).all(|r| {
            let net = v.net(r);
            net == NetId::NONE || v.kind(r) != NetKind::Signal || v.is_low(net)
        })
}

impl Builder<'_> {
    /// What is on the ready boards.
    pub(crate) fn ready(&mut self, part: u32, own: &Ready) {
        let v = self.view;
        let end = |rail: usize| v.ready_rail(part, own, rail);
        let ground = v.ground(part);
        for &(from, to, way) in own.ways {
            // Nothing is joined there, so that regulator does nothing.
            let is_open = matches!(end(from), End::Inside(..))
                && own.usb != Some(from)
                && own.ways.iter().all(|w| w.1 != from);
            if is_open {
                continue;
            }
            let (from, to) = (end(from), end(to));
            let does = match way {
                Way::Diode => Does::Diode(Curve::Schottky),
                Way::Wire => Does::Diode(Curve::Ideal(0.1)),
                Way::Linear(volts, drop) => Does::Linear { volts, drop, ohms: drop / own.gives },
                Way::Coil(volts) => Does::Switching { volts, loss: Loss { ..USUAL }, is_up: true },
            };
            match way {
                Way::Diode | Way::Wire => self.add(part, does, [from, to]),
                Way::Linear(..) => self.add(part, does, [from, to, ground, to]),
                Way::Coil(_) => self.add(part, does, [from, to, ground, to, ground]),
            }
        }
        // What it has beside its regulator and its processor.
        let mut made: Vec<End> = own.ways.iter().map(|w| end(w.1)).collect();
        made.dedup();
        for rail in made {
            self.add(part, Does::Capacitor { farads: 10e-6 }, [rail, ground]);
        }
        let (rail, normal, most) = own.core;
        self.add(part, Does::Load { normal, most, volts: 1.0 }, [end(rail), ground]);
        if let Some((rail, ohms)) = own.rest {
            self.add(part, Does::Resistor { ohms }, [end(rail), ground]);
        }
        for (k, lamp) in own.lamps.iter().enumerate() {
            let [middle, inner] = inside(part, k);
            let pin = v.ready_pad(part, own, lamp.pin).map_or(inner, End::Pad);
            let light = Does::Diode(Curve::Light(lamp.volts));
            let resistor = Does::Resistor { ohms: lamp.ohms };
            if lamp.is_low {
                self.add(part, light, [middle, pin]);
                self.add(part, resistor, [end(rail), middle]);
            } else {
                self.add(part, light, [pin, middle]);
                self.add(part, resistor, [middle, ground]);
            }
        }
        let volts = own.ways.iter().rev().find_map(|w| match w.2 {
            Way::Linear(volts, _) | Way::Coil(volts) => Some(volts),
            _ => None,
        });
        let makes = volts.map_or(String::new(), |v| format!("makes {} V for up to {} by itself, and ", three(v), amps(own.gives)));
        let says = format!("a ready board that {makes}takes {normal_ma} for its processor", normal_ma = amps(normal));
        self.say(part, Grade::Known, says);
    }

    /// The supplies that a ready board makes, and its USB cable if nothing else brings it power.
    pub(crate) fn ready_power(&mut self, rails: &mut Rails, inputs: &mut Vec<Input>, outs: &[NetId]) {
        let v = self.view;
        let all: Vec<(u32, &Ready)> =
            (0..self.parts.len() as u32).filter(|p| !v.is_absent(*p)).filter_map(|p| Some((p, v.ready(p)?))).collect();
        for &(part, own) in &all {
            for &(_, to, way) in own.ways {
                let volts = match way {
                    Way::Linear(volts, _) | Way::Coil(volts) => volts,
                    Way::Diode | Way::Wire => 5.0,
                };
                if let Some(net) = v.ready_rail(part, own, to).net(&v) {
                    rails.learn(net, volts);
                }
            }
            let Some(usb) = own.usb else { continue };
            let is_brought = (0..own.rails.len()).any(|rail| {
                let Some(net) = v.ready_rail(part, own, rail).net(&v) else { return false };
                rails.nets[rails.of(net) as usize].iter().any(|&net| {
                    outs.contains(&net) || v.on(net).iter().any(|r| r.part != part && is_entry(&v, r.part))
                })
            });
            // A switch, a fuse or a diode may be between a battery and the ready board.
            let is_behind = (0..own.rails.len()).any(|rail| {
                let Some(net) = v.ready_rail(part, own, rail).net(&v) else { return false };
                v.on(net).iter().any(|r| {
                    let is_way = matches!(
                        v.part_kind(r.part),
                        Kind::Switch | Kind::Fuse | Kind::Diode | Kind::Transistor | Kind::Jumper
                    );
                    let beyond = || v.pads(r.part).filter(|o| v.net(*o) != net && v.kind(*o) != NetKind::Ground);
                    is_way && beyond().any(|o| v.on(v.net(o)).iter().any(|e| is_entry(&v, e.part)))
                })
            });
            if is_brought || is_behind {
                continue;
            }
            let end = v.ready_rail(part, own, usb);
            let element = self.elements.len();
            self.add(part, Does::Source { volts: 5.0, ohms: 0.25 }, [end, v.ground(part)]);
            let net = end.net(&v).unwrap_or(NetId::NONE);
            if net != NetId::NONE {
                rails.learn(net, 5.0);
            }
            inputs.push(Input {
                element,
                net,
                part: Some(part),
                volts: 5.0,
                is_guess: false,
                cells: 0,
                is_mains: false,
                span: None,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_are_known_by_many_names() {
        for (names, chip) in [
            ("ARDUINO_NANO_V3.X ARDUINO_NANO", "ATMEGA328P"),
            ("ARDUINO NANO ARDUINO_NANO_WITHMOUNTINGHOLES ARDUINO_NANO_V2.X", "ATMEGA328P"),
            ("ARDUINO_UNO_R3", "ATMEGA328P"),
            ("RASPBERRYPI_PICO", "RP2040"),
            ("RASPBERRYPI_PICO_W", "RP2040"),
            ("RASPBERRYPI_PICO_DEBUG", "RP2040"),
            ("PICO", "RP2040"),
            ("XIAO-RP2040-DIP", "RP2040"),
            ("BLUEPILL_STM32F103C", "STM32F103C8T6"),
            ("BLUE-PILL", "STM32F103C8T6"),
        ] {
            assert_eq!(of_name(names).map(|r| r.chip), Some(chip), "{names}");
        }
        for other in [
            "ARDUINO_NANO_EVERY", "ARDUINO_NANO_ESP32", "ARDUINO_NANO_RP2040_CONNECT", "RASPBERRYPI_PICO_2",
            "RP2040", "PICOBLADE", "ARDUINO_UNO_R4", "ATMEGA328P-PU", "XIAO-RP2350",
        ] {
            assert!(of_name(other).is_none(), "{other}");
        }
    }

    #[test]
    fn pins_lead_to_the_processor() {
        let nano = of_name("ARDUINO_NANO").unwrap();
        let pin = |port: u8, bit: u8| Some(Leg::Pin(usize::from((port - b'B') * 8 + bit)));
        assert_eq!(nano.leg("D13", "16"), pin(b'B', 5));
        assert_eq!(nano.leg("SDA/A4", ""), pin(b'C', 4));
        assert_eq!(nano.leg("D1/TX", "1"), pin(b'D', 1));
        assert_eq!(nano.leg("", "2"), pin(b'D', 0));
        assert_eq!(nano.leg("A7", ""), Some(Leg::Analog(7)));
        assert_eq!(nano.leg("RESET", ""), Some(Leg::Reset));
        assert_eq!((nano.leg("+5V", ""), nano.leg("VIN", ""), nano.leg("GND", "")), (None, None, None));
        let pill = of_name("BLUEPILL").unwrap();
        assert_eq!((pill.leg("PC13", ""), pill.leg("B12", ""), pill.leg("R", "")), (Some(Leg::Pin(45)), Some(Leg::Pin(28)), Some(Leg::Reset)));
        let xiao = of_name("XIAO-RP2040").unwrap();
        assert_eq!(xiao.leg("GPIO26/ADC0/A0/D0", "1"), Some(Leg::Pin(26)));
        assert_eq!(xiao.leg("D10", ""), Some(Leg::Pin(3)));
        let pico = of_name("RASPBERRYPI_PICO").unwrap();
        assert_eq!((pico.leg("GPIO16", "21"), pico.leg("RUN", "30")), (Some(Leg::Pin(16)), Some(Leg::Reset)));
        assert_eq!(pico.leg("", "21"), None);
        let uno = of_name("ARDUINO_UNO_R3").unwrap();
        assert_eq!((uno.leg("", "28"), uno.leg("D13", "28"), uno.leg("", "5")), (pin(b'B', 5), pin(b'B', 5), None));
        let without_lamp = of_name("RASPBERRYPI_PICO_W").unwrap();
        assert!(without_lamp.lamps.is_empty() && !without_lamp.lacks.is_empty() && pico.lacks.is_empty());
    }
}
