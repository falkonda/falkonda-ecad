//! What a product has to know of one of its boards: its parts, its nets, and where its plugs are. The schematic
//! says what is joined, as it is ahead of the board while one works. The board says where the plugs are, and is
//! enough if there is no schematic.

use ecad_board::{Board, Layer, PadKind};
use ecad_intent::Intent;
use ecad_roles::{Kind, NetKind, Pins, Roles};
use ecad_rules::{NoShapes, Rules};
use ecad_schematic::{Audience, Design, Nets, PinKind};
use std::collections::HashMap;
use std::path::Path;

#[derive(Clone, Debug, Default)]
pub struct Member {
    pub parts: Vec<Part>,
    pub nets: Vec<Net>,
}

#[derive(Clone, Debug)]
pub struct Part {
    pub reference: String,
    pub value: String,
    /// `Library:Name`, or empty.
    pub footprint: String,
    pub symbol: String,
    pub sort: Sort,
    /// Those with the same number are one.
    pub pins: Vec<Pin>,
    /// Where it is on the board, if it is on one.
    pub stands: Option<Stands>,
}

/// What a part does to the nets it is on, as far as matters here.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sort {
    Plug,
    Resistor,
    Capacitor,
    /// Works by itself, or with other boards.
    Chip,
    /// A test pad or a hole, which does nothing.
    Idle,
    /// Something that lets a current through, or makes one: coils, fuses, transistors, batteries.
    Other,
}

#[derive(Clone, Debug)]
pub struct Pin {
    pub number: String,
    pub name: String,
    pub kind: Option<PinKind>,
    pub net: Option<usize>,
}

/// A part on its board.
#[derive(Clone, Debug)]
pub struct Stands {
    /// Millimetres on the board, x to the right and y down.
    pub at: [f64; 2],
    pub degrees: f64,
    pub is_behind: bool,
    /// Its pads as one sees them who looks at the side it is on, y up, before it is turned.
    pub pads: Vec<Pad>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Pad {
    pub number: String,
    pub at: [f64; 2],
    pub is_through: bool,
}

#[derive(Clone, Debug)]
pub struct Net {
    /// As the file has it.
    pub name: String,
    pub kind: NetKind,
    /// What the name says.
    pub volts: Option<f64>,
    /// The most that it may carry, if anything tells.
    pub amps: Option<f64>,
    /// Places in [`Member::parts`] and [`Part::pins`].
    pub pins: Vec<(usize, usize)>,
}

impl Net {
    /// The name as people say it, in capitals and without its sheets. `None` if nobody gave it one.
    pub fn own_name(&self) -> Option<String> {
        ecad_roles::own_name(&self.name).filter(|n| !n.is_empty())
    }

    /// The same as it is written.
    pub fn title(&self) -> Option<String> {
        self.own_name()?;
        let name = ecad_sexpr::markup::unescape(&ecad_sexpr::markup::level(&self.name));
        Some(name.rsplit('/').next().unwrap_or(&name).to_owned())
    }
}

impl Member {
    /// Reads the files of a project. Either of the two is enough.
    pub fn open(project: &Path) -> Result<Member, String> {
        let (page, board) = (project.with_extension("kicad_sch"), project.with_extension("kicad_pcb"));
        let old = project.with_extension("sch");
        let page = [page, old].into_iter().find(|p| p.is_file());
        if page.is_none() && !board.is_file() {
            return Err(format!("{} has neither a schematic nor a board", project.with_extension("").display()));
        }
        let (design, board) = rayon::join(
            || page.map(|p| Design::load(&p).map_err(|e| e.to_string())).transpose(),
            || board.is_file().then(|| Board::open(&board).map_err(|e| format!("{}: {e}", board.display()))).transpose(),
        );
        Ok(Member::new(design?.as_ref(), board?.as_ref()))
    }

    pub fn new(design: Option<&Design>, board: Option<&Board>) -> Member {
        // A schematic without parts says nothing yet about a board that has some.
        let design = design.filter(|d| !d.parts.is_empty() || board.is_none_or(|b| b.footprints.is_empty()));
        let from_board = board.map(|b| of_board(b, design));
        let Some(design) = design else { return from_board.unwrap_or_default() };
        let mut out = of_design(design);
        let Some(on_board) = from_board else { return out };
        let places: HashMap<&str, &Part> = on_board.parts.iter().map(|p| (&*p.reference, p)).collect();
        for p in &mut out.parts {
            if let Some(there) = places.get(&*p.reference) {
                p.stands.clone_from(&there.stands);
                // The board knows more of what a part is, by its pads.
                p.sort = there.sort;
            }
        }
        let known: HashMap<&str, &Net> = on_board.nets.iter().map(|n| (&*n.name, n)).collect();
        for n in &mut out.nets {
            if let Some(there) = known.get(&*n.name) {
                n.amps = there.amps;
                if n.kind == NetKind::Signal && there.kind == NetKind::Supply {
                    n.kind = NetKind::Supply;
                }
            }
        }
        out
    }

    pub fn part(&self, reference: &str) -> Option<usize> {
        self.parts.iter().position(|p| p.reference == reference)
    }

    /// The parts that something can be plugged into.
    pub fn plugs(&self) -> impl Iterator<Item = &Part> {
        self.parts.iter().filter(|p| p.sort == Sort::Plug)
    }

    pub fn net_of(&self, pin: &Pin) -> Option<&Net> {
        pin.net.map(|n| &self.nets[n])
    }

    /// The net if anything else is on it than this part.
    pub fn leads(&self, part: usize, pin: usize) -> Option<usize> {
        let net = self.parts[part].pins[pin].net?;
        self.nets[net].pins.iter().any(|p| p.0 != part).then_some(net)
    }
}

impl Part {
    pub fn pin(&self, number: &str) -> Option<usize> {
        self.pins.iter().position(|p| p.number == number)
    }

    /// The pins that a cable or another plug meets. Tabs and shields only hold the plug.
    pub fn contacts(&self) -> impl Iterator<Item = (usize, &Pin)> {
        self.pins.iter().enumerate().filter(|(_, p)| is_contact(&p.number))
    }
}

pub(crate) fn is_contact(number: &str) -> bool {
    let upper = number.to_uppercase();
    !number.is_empty() && !["MP", "SH", "MT", "SHIELD", "PAD", "EP"].iter().any(|t| upper.starts_with(t))
}

fn letters(reference: &str) -> &str {
    reference.split(|c: char| !c.is_ascii_alphabetic()).next().unwrap_or("")
}

/// For a part that is on no board yet.
fn sort_of(reference: &str, symbol: &str, footprint: &str, pins: usize) -> Sort {
    let library = symbol.split(':').next().unwrap_or("");
    let package = footprint.split(':').next().unwrap_or("");
    if library.starts_with("Connector") || package.starts_with("Connector") || package.starts_with("TerminalBlock") {
        return if pins <= 1 && !package.contains("Connector_") { Sort::Idle } else { Sort::Plug };
    }
    match letters(&reference.to_uppercase()) {
        "J" | "P" | "CN" | "CON" | "CONN" | "X" if pins > 1 && !library.starts_with("Device") => Sort::Plug,
        "R" | "RN" | "RV" => Sort::Resistor,
        "C" => Sort::Capacitor,
        "TP" | "H" | "MH" | "FID" => Sort::Idle,
        "U" | "IC" => Sort::Chip,
        _ => Sort::Other,
    }
}

fn of_design(design: &Design) -> Member {
    let nets = Nets::new(design);
    let mut out = Member::default();
    let mut places: HashMap<String, usize> = HashMap::new();
    for c in design.components(&nets, Audience::Board) {
        let sort = sort_of(&c.reference, &c.lib_id, &c.footprint, c.terminals.len());
        // A plug that is put in later is still one to join.
        if (c.dnp && sort != Sort::Plug) || c.reference.starts_with('#') {
            continue;
        }
        let part = out.parts.len();
        let mut pins: Vec<Pin> = Vec::new();
        for t in &c.terminals {
            if pins.iter().any(|p| p.number == t.number) {
                continue;
            }
            // A crossed out pin stays open on purpose.
            let is_open = t.net.is_empty() || t.no_connect || t.net.starts_with("unconnected-(");
            let net = (!is_open).then(|| {
                *places.entry(t.net.clone()).or_insert_with(|| {
                    out.nets.push(Net { name: t.net.clone(), kind: NetKind::Signal, volts: None, amps: None, pins: Vec::new() });
                    out.nets.len() - 1
                })
            });
            if let Some(net) = net {
                out.nets[net].pins.push((part, pins.len()));
            }
            pins.push(Pin { number: t.number.clone(), name: t.name.clone(), kind: Some(t.kind), net });
        }
        out.parts.push(Part {
            sort,
            reference: c.reference,
            value: c.value,
            footprint: c.footprint,
            symbol: c.lib_id,
            pins,
            stands: None,
        });
    }
    for i in 0..out.nets.len() {
        let kind = kind_of(&out, i);
        let net = &mut out.nets[i];
        (net.kind, net.volts) = (kind, ecad_intent::volts(&net.name));
    }
    out
}

/// What a net is for, by its name, or else by what takes or gives power there.
fn kind_of(member: &Member, net: usize) -> NetKind {
    let net = &member.nets[net];
    let on = |kind| net.pins.iter().any(|&(p, i)| member.parts[p].pins[i].kind == Some(kind));
    match NetKind::of_name(&net.name) {
        Some(kind) => kind,
        // `VBUS_EN` is a signal, even where a power pin reads it.
        None if net.own_name().is_none() && (on(PinKind::PowerOut) || on(PinKind::PowerIn)) => NetKind::Supply,
        None if on(PinKind::PowerOut) => NetKind::Supply,
        None => NetKind::Signal,
    }
}

fn of_board(board: &Board, design: Option<&Design>) -> Member {
    let pins = design.map(|d| Pins::of(board, d)).unwrap_or_default();
    let roles = Roles::with_pins(board, &Default::default(), &pins);
    let intent = Intent::of(board, &roles, &Rules::load(board, &NoShapes));
    let mut out = Member {
        nets: board
            .nets
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let known = intent.nets.get(i);
                Net {
                    name: name.to_string(),
                    // A net with one pad on its board does nothing there, but may on the next one.
                    kind: match roles.nets.get(i).map_or(NetKind::None, |n| n.kind) {
                        NetKind::None if !name.is_empty() => NetKind::of_name(name).unwrap_or(NetKind::Signal),
                        kind => kind,
                    },
                    volts: known.and_then(|n| n.volts).or_else(|| ecad_intent::volts(name)),
                    amps: known.and_then(|n| Some(n.amps.as_ref()?.amps)),
                    pins: Vec::new(),
                }
            })
            .collect(),
        parts: Vec::new(),
    };
    for (f, role) in board.footprints.iter().zip(&roles.parts) {
        if f.has_attribute("dnp") && role.kind != Kind::Connector {
            continue;
        }
        let part = out.parts.len();
        let mut own: Vec<Pin> = Vec::new();
        // The roles leave out nets that end on this board, but a plug takes them to the next one.
        for (pad, there) in role.pads.iter().zip(&f.pads).filter(|(p, _)| !p.number.is_empty()) {
            if own.iter().any(|p| p.number == pad.number) {
                continue;
            }
            let i = there.net.0 as usize;
            let is_open = there.net == ecad_board::NetId::NONE || i >= out.nets.len() || out.nets[i].name.starts_with("unconnected-(");
            let net = (!is_open).then_some(i);
            if let Some(net) = net {
                out.nets[net].pins.push((part, own.len()));
            }
            own.push(Pin { number: pad.number.clone(), name: pad.function.clone(), kind: pad.pin, net });
        }
        let mm = |v: i32| f64::from(v) / f64::from(ecad_geom::MM);
        let is_behind = f.side == Layer::B_CU;
        let pads = f.pads.iter().zip(&role.pads).filter(|(p, _)| p.kind != PadKind::Mechanical && !p.number.is_empty());
        out.parts.push(Part {
            reference: f.reference().to_owned(),
            value: f.value().to_owned(),
            footprint: f.lib_id.clone(),
            symbol: String::new(),
            sort: match role.kind {
                Kind::Connector => Sort::Plug,
                Kind::Resistor => Sort::Resistor,
                Kind::Capacitor => Sort::Capacitor,
                Kind::Chip => Sort::Chip,
                Kind::TestPoint | Kind::MountingHole | Kind::Fiducial | Kind::Graphic | Kind::Shield => Sort::Idle,
                _ => Sort::Other,
            },
            pins: own,
            stands: Some(Stands {
                at: [mm(f.transform.translate.x), mm(f.transform.translate.y)],
                degrees: f.transform.rotate.0,
                is_behind,
                pads: pads
                    .map(|(p, role)| Pad {
                        number: p.number.clone(),
                        // The file has parts on the back as seen through the board.
                        at: [if is_behind { -mm(role.at.x) } else { mm(role.at.x) }, -mm(role.at.y)],
                        is_through: p.kind == PadKind::ThroughHole,
                    })
                    .collect(),
            }),
        });
    }
    out
}
