//! What the side panel says about something on the board.

use crate::document::{Document, Goal, Target, layer_in_words, layer_title, track_length};
use crate::keep;
use crate::printed;
use crate::settings::Setting;
use ecad_board::{BarcodeKind, DimensionKind, Layer, LayerSet, NetId, PadKind, PadShape, Text, ViaKind};
use ecad_geom::Nm;
use ecad_scene::{DimensionDrawing, Source};
use std::borrow::Cow;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Unit {
    #[default]
    Millimetre,
    Mil,
    Inch,
}

impl Unit {
    pub const ALL: [Unit; 3] = [Unit::Millimetre, Unit::Mil, Unit::Inch];

    pub fn next(self) -> Unit {
        match self {
            Unit::Millimetre => Unit::Mil,
            Unit::Mil => Unit::Inch,
            Unit::Inch => Unit::Millimetre,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Unit::Millimetre => "mm",
            Unit::Mil => "mil",
            Unit::Inch => "in",
        }
    }

    /// Nanometres in one.
    pub fn size(self) -> f64 {
        match self {
            Unit::Millimetre => 1e6,
            Unit::Mil => 25_400.0,
            Unit::Inch => 25_400_000.0,
        }
    }

    /// A coordinate, always with the same number of digits.
    pub fn place(self, nm: f64) -> String {
        let digits = match self {
            Unit::Millimetre => 3,
            Unit::Mil => 1,
            Unit::Inch => 4,
        };
        format!("{:.digits$}", nm / self.size())
    }

    /// A length, without zeros at the end.
    pub fn length(self, nm: f64) -> String {
        let digits = match self {
            Unit::Millimetre => 4,
            Unit::Mil => 2,
            Unit::Inch => 5,
        };
        let s = format!("{:.digits$}", nm / self.size());
        let s = s.trim_end_matches('0').trim_end_matches('.');
        format!("{} {}", if s == "-0" { "0" } else { s }, self.name())
    }

    pub(crate) fn size_of(self, x: Nm, y: Nm) -> String {
        if x == y {
            return self.length(x as f64);
        }
        self.sides(x, y)
    }

    /// Both sides, also of a square: "36 mm" alone doesn't say that a board is one.
    pub(crate) fn sides(self, x: Nm, y: Nm) -> String {
        let x = self.length(x as f64);
        let x = x.trim_end_matches(self.name()).trim_end();
        format!("{x} × {}", self.length(y as f64))
    }
}

/// Something else to look at.
#[derive(Clone, PartialEq, Debug)]
pub struct Link {
    pub label: String,
    pub note: String,
    pub target: Goal,
}

#[derive(Clone, PartialEq, Default, Debug)]
pub struct Facts {
    pub kind: String,
    pub title: String,
    pub rows: Vec<(&'static str, String)>,
    /// More rows, under names that people chose.
    pub fields: Vec<(String, String)>,
    pub links_title: String,
    pub links: Vec<Link>,
}

impl Document {
    /// The same inside of a sentence.
    pub(crate) fn layer_in_words(&self, l: Layer) -> String {
        let user = self.board.layers.iter().find(|d| d.layer == l);
        layer_in_words(l, user.and_then(|d| d.user_name.as_deref()))
    }

    /// What a layer is, as the list of layers says it.
    pub fn layer_name(&self, l: Layer) -> String {
        let user = self.board.layers.iter().find(|d| d.layer == l);
        layer_title(l, user.and_then(|d| d.user_name.as_deref()))
    }

    fn layer_names(&self, set: LayerSet) -> String {
        let names: Vec<String> = set.iter().map(|l| self.layer_name(l)).collect();
        names.join(", ")
    }

    /// A few words for the status bar.
    pub fn brief(&self, t: Target) -> String {
        let f = self.facts(t, Unit::Millimetre);
        let net = self.net_shown(self.net_of(t));
        match t {
            Target::Item(_) if !net.is_empty() && net != f.title => {
                format!("{}  {}  {net}", f.kind, f.title)
            }
            _ => format!("{}  {}", f.kind, f.title),
        }
        .trim()
        .to_owned()
    }

    pub fn facts(&self, t: Target, unit: Unit) -> Facts {
        if let Some(pages) = &self.pages {
            return self.page_facts(pages, t, unit);
        }
        match t {
            Target::Part(f) => self.part_facts(f, unit),
            Target::Net(n) => self.net_facts(n, unit),
            Target::Item(i) => {
                let item = *self.item(i);
                let mut facts = self.item_facts(i, item.source, unit);
                if item.net != NetId::NONE {
                    facts.links_title = "Net".to_owned();
                    facts.links.insert(0, self.net_link(item.net));
                }
                facts
            }
        }
    }

    /// A text as it is drawn, on one line.
    fn words(&self, t: &Text) -> String {
        let text = ecad_scene::shown(&t.text, &self.board, None, &t.layer.name());
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    pub(crate) fn net_link(&self, n: NetId) -> Link {
        let target = Goal::Here(Target::Net(n));
        Link { label: self.net_shown(n), note: "Show all of it".to_owned(), target }
    }

    fn part_facts(&self, f: u32, unit: Unit) -> Facts {
        let fp = &self.board.footprints[f as usize];
        let side = if fp.side == Layer::B_CU { "back" } else { "front" };
        let at = fp.transform.translate;
        let mut rows = vec![
            ("Value", fp.value().to_owned()),
            ("Footprint", fp.lib_id.clone()),
            ("X", unit.length(at.x as f64)),
            ("Y", unit.length(at.y as f64)),
            ("Rotation", degrees(fp.transform.rotate.0)),
            ("Place", keep::words(keep::field_of(fp), unit)),
            (printed::ROW, printed::words(fp)),
            ("Fitted", if fp.has_attribute("dnp") { "no" } else { "yes" }.to_owned()),
        ];
        if fp.locked {
            rows.push(("Locked", "yes".to_owned()));
        }
        rows.retain(|r| !r.1.is_empty());
        let links = fp
            .pads
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.number.is_empty())
            .filter_map(|(i, p)| {
                Some(Link {
                    label: p.number.clone(),
                    note: seen_from(fp.reference(), self.net_name(p.net), self.pads_on(p.net)),
                    target: Goal::Here(Target::Item(self.pad_item(f, i as u32)?)),
                })
            })
            .collect();
        Facts {
            kind: format!("Part on the {side}"),
            title: fp.reference().to_owned(),
            rows,
            links_title: "Pads".to_owned(),
            links,
            ..Facts::default()
        }
    }

    /// What can only be on or off about a thing, and whether it is.
    fn ticks_of(&self, t: Target, unit: Unit) -> Vec<(String, String)> {
        let all = self.settings(t).into_iter().filter(|(_, s)| s.is_tick());
        all.map(|(name, s)| (name, self.setting(t, &s, unit))).collect()
    }

    /// The pads on a net, with their parts.
    fn pads_on(&self, n: NetId) -> impl Iterator<Item = (String, String)> + '_ {
        self.net_items(n).iter().filter_map(|&i| match self.item(i).source {
            Source::Pad { footprint, pad } => {
                let fp = &self.board.footprints[footprint as usize];
                Some((fp.reference().to_owned(), fp.pads[pad as usize].number.clone()))
            }
            _ => None,
        })
    }

    fn net_facts(&self, n: NetId, unit: Unit) -> Facts {
        let mut links = Vec::new();
        let (mut tracks, mut vias, mut zones) = (0, 0, 0);
        for &i in self.net_items(n) {
            match self.item(i).source {
                Source::Pad { footprint, pad } => {
                    let fp = &self.board.footprints[footprint as usize];
                    links.push(Link {
                        label: format!("{}  {}", fp.reference(), fp.pads[pad as usize].number),
                        note: fp.value().to_owned(),
                        target: Goal::Here(Target::Item(i)),
                    });
                }
                Source::Track(_) => tracks += 1,
                Source::Via(_) => vias += 1,
                Source::Zone(_) | Source::FootprintZone { .. } => zones += 1,
                _ => {}
            }
        }
        let mut rows = vec![("Pads", links.len().to_string())];
        let open = self.loose.as_ref().map_or(0, |l| l.count_of(n));
        rows.extend((open > 0).then(|| ("Still to connect", open.to_string())));
        if tracks > 0 {
            rows.push(("Track length", unit.length(self.net_length(n).round())));
            rows.push(("Tracks", tracks.to_string()));
        }
        rows.extend((vias > 0).then(|| ("Vias", vias.to_string())));
        rows.extend((zones > 0).then(|| ("Copper areas", zones.to_string())));
        Facts {
            kind: "Net".to_owned(),
            title: self.net_shown(n),
            rows,
            links_title: "Pads".to_owned(),
            links,
            ..Facts::default()
        }
    }

    fn item_facts(&self, item: u32, source: Source, unit: Unit) -> Facts {
        let board = &self.board;
        let part = |f: u32| {
            let fp = &board.footprints[f as usize];
            (
                fp,
                vec![Link {
                    label: fp.reference().to_owned(),
                    note: fp.value().to_owned(),
                    target: Goal::Here(Target::Part(f)),
                }],
            )
        };
        let text_rows = |t: &Text| {
            vec![("Layer", self.layer_name(t.layer)), ("Size", unit.size_of(t.size.x, t.size.y))]
        };
        match source {
            Source::Track(i) => {
                let t = &board.tracks[i as usize];
                Facts {
                    kind: if t.mid.is_some() { "Track arc" } else { "Track" }.to_owned(),
                    title: self.layer_name(t.layer),
                    rows: vec![
                        ("Width", unit.length(t.width as f64)),
                        ("Length", unit.length(track_length(t).round())),
                    ],
                    ..Facts::default()
                }
            }
            Source::Via(i) => {
                let v = &board.vias[i as usize];
                let kind = match v.kind {
                    ViaKind::Through => "Via",
                    ViaKind::Blind => "Blind via",
                    ViaKind::Buried => "Buried via",
                    ViaKind::Micro => "Micro via",
                };
                let span = format!("{} to {}", self.layer_name(v.top), self.layer_name(v.bottom));
                Facts {
                    kind: kind.to_owned(),
                    title: span,
                    rows: vec![
                        ("Diameter", unit.length(v.size_on(v.top) as f64)),
                        ("Hole", unit.length(v.drill as f64)),
                        ("X", unit.length(v.position.x as f64)),
                        ("Y", unit.length(v.position.y as f64)),
                    ],
                    ..Facts::default()
                }
            }
            Source::Pad { footprint, pad } => {
                let (fp, links) = part(footprint);
                let p = &fp.pads[pad as usize];
                let side = if fp.side == Layer::B_CU { Layer::B_CU } else { Layer::F_CU };
                let copper = p.stack.on(side);
                let shape = match copper.shape {
                    PadShape::Circle => "circle",
                    PadShape::Oval => "oval",
                    PadShape::Rect => "rectangle",
                    PadShape::RoundRect { .. } => "rounded rectangle",
                    PadShape::ChamferedRect { .. } => "rectangle with cut corners",
                    PadShape::Trapezoid { .. } => "trapezoid",
                    PadShape::Custom { .. } => "custom",
                };
                let size = unit.size_of(copper.size.x, copper.size.y);
                let mut rows = vec![("Size", size), ("Shape", shape.to_owned())];
                if let Some(d) = p.drill {
                    let size = if d.slot {
                        unit.size_of(d.size.x, d.size.y)
                    } else {
                        unit.length(d.size.x as f64)
                    };
                    rows.push(("Hole", size));
                }
                Facts {
                    kind: match p.kind {
                        PadKind::Mechanical => "Hole",
                        _ => "Pad",
                    }
                    .to_owned(),
                    title: format!("{} {}", fp.reference(), p.number).trim().to_owned(),
                    rows,
                    links_title: "Part".to_owned(),
                    links,
                    ..Facts::default()
                }
            }
            Source::Zone(i) if board.zones[i as usize].keepout.is_some() => {
                let z = &board.zones[i as usize];
                let (kind, title) = ecad_flex::heading(&z.name).unwrap_or_else(|| {
                    const OTHER: &str = "Keep-out area";
                    (OTHER, if z.name.is_empty() { OTHER.to_owned() } else { z.name.clone() })
                });
                Facts {
                    kind: kind.to_owned(),
                    title,
                    fields: self.ticks_of(Target::Item(item), unit),
                    ..Facts::default()
                }
            }
            Source::Zone(i) => {
                let z = &board.zones[i as usize];
                let ticks = self.ticks_of(Target::Item(item), unit);
                let layers = ("Layers", self.layer_names(z.layers));
                let net = match z.net {
                    NetId::NONE => crate::settings::NO_NET.to_owned(),
                    net => self.net_shown(net),
                };
                Facts {
                    kind: "Copper area".to_owned(),
                    title: if z.name.is_empty() {
                        net.rsplit('/').next().unwrap_or(&net).to_owned()
                    } else {
                        z.name.clone()
                    },
                    rows: [
                        ("Net", net),
                                                ("Priority", z.priority.to_string()),
                        ("Clearance", unit.length(z.clearance as f64)),
                        ("Thinnest part", unit.length(z.min_thickness as f64)),
                    ]
                    .into_iter()
                    .chain(ticks.is_empty().then_some(layers))
                    .collect(),
                    fields: ticks,
                    ..Facts::default()
                }
            }
            Source::Shape(i) => {
                let s = &board.shapes[i as usize];
                Facts {
                    kind: "Drawing".to_owned(),
                    title: self.layer_names(s.layers),
                    rows: vec![("Line width", unit.length(s.width as f64))],
                    ..Facts::default()
                }
            }
            Source::Text(i) => {
                let t = &board.texts[i as usize];
                Facts {
                    kind: "Text".to_owned(),
                    title: self.words(t),
                    rows: text_rows(t),
                    ..Facts::default()
                }
            }
            Source::TextBox(i) => {
                let t = &board.text_boxes[i as usize].text;
                Facts {
                    kind: "Text box".to_owned(),
                    title: self.words(t),
                    rows: text_rows(t),
                    ..Facts::default()
                }
            }
            Source::Table(i) => {
                let t = &board.tables[i as usize];
                let rows = t.cells.len() / t.columns.max(1);
                Facts {
                    kind: "Table".to_owned(),
                    title: format!("{} × {rows}", t.columns),
                    rows: vec![("Layer", self.layer_name(t.layer))],
                    ..Facts::default()
                }
            }
            Source::Node(_) | Source::Pin { .. } | Source::Frame(_) => Facts::default(),
            Source::Target(i) => {
                let t = &board.targets[i as usize];
                Facts {
                    kind: "Alignment target".to_owned(),
                    title: self.layer_name(t.layer),
                    rows: vec![("Size", unit.length(t.size as f64))],
                    ..Facts::default()
                }
            }
            Source::Barcode(i) => {
                let b = &board.barcodes[i as usize];
                let kind = match b.kind {
                    BarcodeKind::Code39 => "Code 39",
                    BarcodeKind::Code128 => "Code 128",
                    BarcodeKind::Qr(_) => "QR",
                    BarcodeKind::MicroQr(_) => "Micro QR",
                    BarcodeKind::DataMatrix => "Data Matrix",
                };
                let size =
                    format!("{} × {}", unit.length(b.size.x as f64), unit.length(b.size.y as f64));
                Facts {
                    kind: "Barcode".to_owned(),
                    title: self.words(&b.text),
                    rows: vec![
                        ("Kind", kind.to_owned()),
                        ("Size", size),
                        ("Layer", self.layer_name(b.layer)),
                    ],
                    ..Facts::default()
                }
            }
            Source::Dimension(i) => {
                let d = &board.dimensions[i as usize];
                let is_note = matches!(d.kind, DimensionKind::Leader { .. });
                let mut rows = vec![("Layer", self.layer_name(d.text.layer))];
                if d.kind != DimensionKind::Center {
                    rows.push(("Letters", unit.size_of(d.text.size.x, d.text.size.y)));
                }
                if !is_note && d.kind != DimensionKind::Center {
                    let now = |s: Setting| self.setting(Target::Item(item), &s, unit);
                    rows.push(("Units", now(Setting::Units)));
                    rows.push(("Digits", now(Setting::Digits)));
                    rows.push(("Before it", now(Setting::Before)));
                    rows.push(("After it", now(Setting::After)));
                }
                Facts {
                    kind: if is_note { "Note" } else { "Size" }.to_owned(),
                    title: match d.kind {
                        DimensionKind::Center => "Middle".to_owned(),
                        _ => DimensionDrawing::new(d, str::to_owned).text.text,
                    },
                    rows,
                    ..Facts::default()
                }
            }
            Source::FootprintShape { footprint, .. }
            | Source::FootprintText { footprint, .. }
            | Source::FootprintZone { footprint, .. }
            | Source::FootprintTextBox { footprint, .. }
            | Source::FootprintTable { footprint, .. }
            | Source::FootprintDimension { footprint, .. }
            | Source::FootprintBarcode { footprint, .. } => {
                let (fp, links) = part(footprint);
                Facts {
                    kind: "Part of".to_owned(),
                    title: fp.reference().to_owned(),
                    links_title: "Part".to_owned(),
                    links,
                    ..Facts::default()
                }
            }
        }
    }
}

/// A net as people read it. Files give nets that nobody named a name made of one of their pins, such
/// as `Net-(D1-A)`, which reads as "D1 pin A" here, and pins without a wire a long one of their own. The
/// "/" that stands before a name of the first sheet is on no label, so it is left out.
pub(crate) fn connected(net: &str) -> Cow<'_, str> {
    if net.starts_with("unconnected-(") {
        return "not connected".into();
    }
    let own = net.rsplit_once("Net-(").and_then(|(_, n)| n.strip_suffix(')'));
    let Some((part, pin)) = own.and_then(|n| n.split_once('-')) else {
        let own = net.strip_prefix('/').unwrap_or(net);
        return if own.contains('{') { ecad_schematic::unescape(own).into() } else { own.into() };
    };
    let pin = ecad_schematic::unescape(pin);
    let (name, pad) = match pin.rsplit_once("-Pad") {
        Some((name, pad)) => (name, format!(" ({pad})")),
        None => (pin.as_str(), String::new()),
    };
    let bare = name.strip_prefix("Pin_").or(name.strip_prefix("Pad"));
    let name = bare.filter(|n| !n.is_empty()).unwrap_or(name);
    format!("{part} pin {name}{pad}").into()
}

/// What a pin of the part `own` is joined to. A net that has its name from this very part says nothing
/// there, so the other end is named instead. `all` are the pins on the net, with their parts.
pub(crate) fn seen_from(own: &str, net: &str, all: impl Iterator<Item = (String, String)>) -> String {
    let is_own = net.rsplit_once("Net-(").is_some_and(|(_, n)| {
        n.strip_prefix(own).is_some_and(|rest| rest.starts_with('-'))
    });
    if !is_own {
        return connected(net).into_owned();
    }
    let mut others: Vec<_> = all.filter(|p| p.0 != own && !p.0.starts_with('#')).collect();
    others.sort_by(|a, b| ecad_schematic::natural_order(&a.0, &b.0));
    match &others[..] {
        [] => connected(net).into_owned(),
        [(part, pin)] => format!("{part} pin {pin}"),
        [(part, pin), more @ ..] => format!("{part} pin {pin} and {} more", more.len()),
    }
}

pub(crate) fn degrees(a: f64) -> String {
    let s = format!("{:.2}", a.rem_euclid(360.0));
    format!("{}°", s.trim_end_matches('0').trim_end_matches('.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nets_that_nobody_named_read_as_their_pin() {
        let shown = [
            ("Net-(D1-A)", "D1 pin A"),
            ("Net-(J1-Pin_1)", "J1 pin 1"),
            ("/power/Net-(R3-Pad2)", "R3 pin 2"),
            ("Net-(U1-VDD-Pad3)", "U1 pin VDD (3)"),
            ("Net-(U2-RX{slash}TX)", "U2 pin RX/TX"),
            ("unconnected-(U1-NC-Pad4)", "not connected"),
            ("/USB_D+", "USB_D+"),
            ("/power/VREF", "power/VREF"),
            ("", ""),
        ];
        for (name, words) in shown {
            assert_eq!(connected(name), words);
        }
    }

    #[test]
    fn a_net_named_after_the_part_itself_tells_the_other_end() {
        let pins = |all: &[(&str, &str)]| {
            all.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect::<Vec<_>>().into_iter()
        };
        let two = [("R8", "1"), ("D10", "K"), ("D9", "K")];
        assert_eq!(seen_from("R8", "Net-(R8-Pad1)", pins(&two)), "D9 pin K and 1 more");
        assert_eq!(seen_from("R8", "Net-(R8-Pad1)", pins(&two[..2])), "D10 pin K");
        assert_eq!(seen_from("D9", "Net-(R8-Pad1)", pins(&two)), "R8 pin 1");
        assert_eq!(seen_from("R8", "GND", pins(&two)), "GND");
        assert_eq!(seen_from("R8", "Net-(R8-Pad1)", pins(&two[..1])), "R8 pin 1");
    }

    #[test]
    fn lengths_are_short_and_exact() {
        assert_eq!(Unit::Millimetre.length(250_000.0), "0.25 mm");
        assert_eq!(Unit::Millimetre.length(12_000_000.0), "12 mm");
        assert_eq!(Unit::Mil.length(254_000.0), "10 mil");
        assert_eq!(Unit::Inch.length(2_540_000.0), "0.1 in");
        assert_eq!(Unit::Millimetre.length(-1.0), "0 mm");
        assert_eq!(Unit::Millimetre.size_of(1_000_000, 500_000), "1 × 0.5 mm");
        assert_eq!(Unit::Millimetre.size_of(1_000_000, 1_000_000), "1 mm");
        assert_eq!(Unit::Millimetre.sides(36_000_000, 36_000_000), "36 × 36 mm");
        assert_eq!(degrees(-90.0), "270°");
    }
}
