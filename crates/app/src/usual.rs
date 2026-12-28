//! Footprints for all parts that have none, without asking for each of them.

use crate::app::{App, Command};
use crate::shelf::{self, Fit};
use crate::theme;
use crate::ui::{Area, Side, id, text};
use ecad_schematic::Audience;
use ecad_sexpr::NodeId;
use std::collections::HashMap;
use std::path::Path;

/// What most circuits begin with, in plain words.
const FIRST: [(&str, &str); 14] = [
    ("Resistor", "Device:R"),
    ("Capacitor", "Device:C"),
    ("Capacitor +", "Device:C_Polarized"),
    ("Inductor", "Device:L"),
    ("Diode", "Device:D"),
    ("LED", "Device:LED"),
    ("NPN", "Device:Q_NPN_BCE"),
    ("N MOSFET", "Device:Q_NMOS_GSD"),
    ("Crystal", "Device:Crystal"),
    ("Button", "Switch:SW_Push"),
    ("Connector 2", "Connector_Generic:Conn_01x02"),
    ("Connector 4", "Connector_Generic:Conn_01x04"),
    ("Ground", "power:GND"),
    ("+5 V", "power:+5V"),
];

/// What a part of the library is, in plain words, if its name alone doesn't say it.
pub(crate) fn plain_name(id: &str) -> Option<String> {
    if let Some(pins) = id.strip_prefix("Connector_Generic:Conn_01x") {
        let count: u32 = pins.parse().ok()?;
        return Some(if count == 1 { "1 pin".to_owned() } else { format!("{count} pins in a row") });
    }
    FIRST.iter().find(|(_, of)| *of == id).map(|(name, _)| (*name).to_owned())
}

/// The same as short as in the list of the usual parts, for other lists.
pub(crate) fn short_name(id: &str) -> Option<String> {
    let pins = id.strip_prefix("Connector_Generic:Conn_01x").and_then(|n| n.parse::<u32>().ok());
    pins.map(|n| format!("Connector {n}")).or_else(|| plain_name(id))
}

/// A usual part by its name in the library alone, as courses ask for it, with its plain name.
pub(crate) fn by_name(name: &str) -> Option<(&'static str, &'static str)> {
    let is_it = |id: &str| id.split_once(':').is_some_and(|(_, own)| own == name);
    FIRST.iter().find(|(_, id)| is_it(id)).copied()
}

/// The description of a part without what only its makers need to know.
pub(crate) fn told(description: &str) -> &str {
    description.split_once(", script generated").map_or(description, |(what, _)| what)
}

/// Of the list.
const COLUMNS: usize = 2;

impl App {
    /// How high the list of the usual parts is.
    pub(crate) const FIRST_PARTS: f32 =
        theme::HEAD_ROW + theme::ROW * FIRST.len().div_ceil(COLUMNS) as f32 + 12.0;

    /// The parts that most circuits begin with, each one click away.
    pub(crate) fn first_parts(&mut self, area: Area) {
        let mut rest = area;
        let head = rest.cut_top(theme::HEAD_ROW);
        rest.cut_top(4.0);
        let more = format!("{} for all", self.keys_for(Command::Part));
        self.ui.head(head, "Usual parts", &more);
        let held = self.drawing.as_ref().and_then(|d| d.part.as_ref());
        // One that is still being read from the libraries counts as well: the click was heard.
        let held = held.map(|h| h.id().to_owned()).or(self.awaited_part().map(str::to_owned));
        let w = rest.w / COLUMNS as f32;
        for row in FIRST.chunks(COLUMNS) {
            let mut line = rest.cut_top(theme::ROW);
            for (name, part) in row {
                let place = line.cut_left(w);
                let r = self.ui.sense(id(("usual part", *part)), place);
                let is_held = held.as_deref() == Some(*part);
                if is_held {
                    self.ui.fill(place, 0.0, self.ui.light);
                } else if r.hovered {
                    self.ui.fill(place, 0.0, theme::HOVER);
                }
                let ink = if is_held { self.ui.light.ink() } else { theme::TEXT };
                self.ui.text(place.inset(theme::PADDING, 0.0), Side::Left, name, text(theme::BODY, ink));
                if r.clicked {
                    self.take_part(part);
                }
            }
        }
    }

    /// Gives every part without a footprint the one that is usual for it: what parts like it have
    /// here already, or a size that can be bought everywhere and soldered by hand.
    pub(crate) fn usual_footprints(&mut self) {
        let Some(doc) = self.doc.as_ref().filter(|d| d.is_schematic()) else { return };
        let folder = doc.path.parent().map(Path::to_owned).unwrap_or_default();
        self.cancel_move();
        self.shelves.want(&folder, self.own_parts.as_deref(), true, &self.compute, &self.wake);
        self.usual = true;
        self.give_usual();
    }

    /// Goes on with that once the libraries have been read.
    pub(crate) fn give_usual(&mut self) {
        if !self.usual {
            return;
        }
        let Some(shelf) = self.shelves.footprint_shelf() else { return };
        self.usual = false;
        let Some(pages) = self.doc.as_ref().and_then(|d| d.pages.as_ref()) else { return };
        let design = &pages.design;
        let used = shelf.named(&shelf::footprints(design, None));
        let mut chosen: HashMap<&str, Option<String>> = HashMap::new();
        let mut given: Vec<(usize, NodeId, String)> = Vec::new();
        let mut open: Vec<String> = Vec::new();
        let mut lost: Vec<String> = Vec::new();
        let mut count = 0;
        for c in design.components(&pages.nets, Audience::Board) {
            if c.dnp {
                continue;
            }
            if !c.footprint.is_empty() {
                // One that is named but cannot be found is nothing to rely on.
                if !shelf.has(&c.footprint) {
                    lost.push(c.reference.clone());
                }
                continue;
            }
            let part = &design.parts[c.part];
            let symbol = design.symbol(part);
            let page = design.sheets[part.sheet].page;
            let footprint = chosen.entry(&symbol.lib_id).or_insert_with(|| {
                let fit = Fit::new(design, page, &[symbol.node]);
                let best = shelf.find_footprints(&used, "", &fit).into_iter().next()?;
                let known = shelf.known(&used, best.at);
                fit.is_sure(known).then(|| known.id.clone())
            });
            let Some(footprint) = footprint else {
                open.push(c.reference.clone());
                continue;
            };
            // The usual size may be too small for this value.
            let larger = ecad_guide::common_size(&c.value, &c.fields, footprint);
            let footprint = larger.as_ref().filter(|l| shelf.has(l)).unwrap_or(footprint);
            count += 1;
            for &p in &c.parts {
                let part = &design.parts[p];
                let page = design.sheets[part.sheet].page;
                given.push((page, design.symbol(part).node, footprint.clone()));
            }
        }
        // One symbol can stand for parts on several sheets.
        given.sort_by_key(|g| (g.0, g.1));
        given.dedup_by_key(|g| (g.0, g.1));
        if !given.is_empty() {
            self.change_design("Choose footprints", |all, _| {
                for (page, node, footprint) in given {
                    all.page(page).set_field(node, "Footprint", &footprint)?;
                }
                Ok(None)
            });
        }
        let parts = |n: usize| if n == 1 { "1 part has".into() } else { format!("{n} parts have") };
        let mut says = match (count, open.is_empty() && lost.is_empty()) {
            (0, true) => "Every part has a footprint already".to_owned(),
            (0, false) => String::new(),
            (n, _) => format!("{} a footprint now. Ctrl Z takes it back", parts(n)),
        };
        for (what, mut list) in
            [("Choose one yourself for", open), ("No library has the footprint named for", lost)]
        {
            if list.is_empty() {
                continue;
            }
            let more = if list.len() > 4 { " and others" } else { "" };
            list.truncate(4);
            let gap = if says.is_empty() { "" } else { ". " };
            says += &format!("{gap}{what} {}{more}", list.join(", "));
        }
        self.tell(says, false);
        self.footprints_are_given();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usual_parts_have_plain_names() {
        assert_eq!(plain_name("Device:C_Polarized").unwrap(), "Capacitor +");
        assert_eq!(plain_name("Connector_Generic:Conn_01x02").unwrap(), "2 pins in a row");
        assert_eq!(plain_name("Connector_Generic:Conn_01x02_Pin"), None);
        // The list of the usual parts and the list of parts below it call a part alike.
        for (name, id) in FIRST {
            assert_eq!(short_name(id).as_deref(), Some(name));
        }
        assert_eq!(plain_name("Timer:NE555P"), None);
        assert_eq!(by_name("R"), Some(("Resistor", "Device:R")));
        assert_eq!(by_name("NE555P"), None);
        assert_eq!(told("Connector, single row, script generated (made/here)"), "Connector, single row");
    }
}
