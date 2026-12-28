//! Draws the connector that power comes in through, for supplies that nothing feeds.

use crate::place::{At, DOWN, Drawer, LEFT, Plan, Thing, RIGHT, Tip, UP, carry_out, steps, width_of};
use crate::room::{Room, STEP};
use ecad_edit::EditError;
use ecad_geom::{Nm, Pt, Rect, pt};
use crate::rail::Runs;
use ecad_roles::NetKind;
use ecad_roles::supply::source;
use ecad_schematic::{Design, Nets};

/// Supplies that one connector brings in. What is left waits for the next one.
const MOST: usize = 7;
/// What was drawn.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Fed {
    /// The connector.
    pub part: Option<String>,
    /// Open ground pins were joined to ground.
    pub is_grounded: bool,
    /// Why there is no connector.
    pub left: Option<&'static str>,
    /// Chips that a regulator feeds now, so that they need no pin of the connector.
    pub runs: Vec<Runs>,
    /// Why others don't run from a regulator that is there, in whole sentences without a full stop.
    pub notes: Vec<String>,
}
/// From its pins to the end of its body, with its name beside it.
const BODY: i32 = 14;

/// An even number of steps that is at least as long.
fn even(long: Nm) -> i32 {
    (long + 2 * STEP - 1) / (2 * STEP) * 2
}

/// Draws a connector for the supplies of these pins, each a sheet and the end of a pin there, and for ground.
/// Open pins get a name for their supply, or the symbol of ground. Only what is on the sheet of the first pin
/// is drawn.
pub fn feed(design: &mut Design, pins: &[(usize, Pt)]) -> Result<Fed, EditError> {
    let nets = Nets::new(design);
    let mut drawer = Drawer::new(design, &nets);
    let Some(&(sheet, _)) = pins.first() else { return Ok(Fed::default()) };
    let chips: Vec<(usize, String)> = drawer
        .view
        .chips
        .iter()
        .flat_map(|c| c.pins.iter().map(|p| (c.part, p.number.clone())))
        .collect();
    let all: Vec<At> = chips.iter().filter_map(|(part, n)| drawer.pin_of(*part, n)).collect();
    let is_ground = |at: &At| {
        let net = at.net.or(at.group);
        net.is_some_and(|n| drawer.view.kinds.get(n) == Some(&NetKind::Ground))
    };
    let mut takers: Vec<At> = Vec::new();
    let mut ground: Option<At> = None;
    let mut open: Vec<At> = Vec::new();
    for (_, at) in pins.iter().filter(|p| p.0 == sheet) {
        let Some(pin) = all.iter().find(|p| design.parts[p.part].sheet == sheet && p.tip == *at) else {
            continue;
        };
        let is_open = pin.net.is_none_or(|n| nets.all[n].items.len() == 1);
        if is_ground(pin) && is_open {
            open.push(*pin);
        } else if is_ground(pin) {
            ground = ground.or(Some(*pin));
        } else if !takers.iter().any(|t| t.net == pin.net || t.group.is_some() && t.group == pin.group) {
            takers.push(*pin);
        }
    }
    if takers.is_empty() && ground.is_none() && open.is_empty() {
        return Ok(Fed::default());
    }
    drawer.rooms.insert(sheet, Room::new(design, sheet));
    let mut chips: Vec<usize> = open.iter().map(|p| drawer.first_of(p.part)).collect();
    chips.dedup();
    for chip in chips {
        drawer.ground_pins(chip);
    }
    let is_grounded = !drawer.things.is_empty();
    takers.retain(|t| !drawer.runs_from(*t));
    let mut notes: Vec<String> = Vec::new();
    // Such a chip gets no pin of the connector, as it is clear where its power comes from.
    takers.retain(|t| {
        let Some((chip, rail)) = drawer.fits(*t) else { return true };
        notes.push(format!(
            "{chip} can run from {} ({} V), but there is no room to draw that. Move them apart, or draw a wire",
            rail.reference, rail.volts
        ));
        false
    });
    takers.truncate(MOST);
    let runs = std::mem::take(&mut drawer.runs);
    for t in &takers {
        let net = t.group.or(t.net);
        for c in &drawer.view.chips {
            let own = c.pins.iter().filter(|p| net.is_some() && p.net == net);
            notes.extend(own.map(|p| source(design, &nets, c.part, &p.name)).find_map(|s| s.why_not(&c.reference)));
        }
    }
    let Some(first) = takers.first().copied() else {
        // Ground alone brings no power in.
        if is_grounded || !runs.is_empty() {
            let plan = Plan { sheet, things: drawer.things, joins: drawer.joins, names: drawer.names };
            let title = if runs.is_empty() { "Connect to ground" } else { "Connect the power" };
            carry_out(design, title, &nets, &[plan])?;
        }
        let left = match (is_grounded, open.is_empty()) {
            (true, _) => None,
            _ if !runs.is_empty() || !notes.is_empty() => None,
            (false, false) => Some("there is no room for ground beside the pin"),
            (false, true) => Some("ground has to reach the place where the power comes in"),
        };
        return Ok(Fed { is_grounded, left, runs, notes, ..Fed::default() });
    };
    let mut tips: Vec<Tip> = takers.iter().map(|t| drawer.tip(*t)).collect();
    tips.dedup();
    // Symbols of supplies stand above, labels below them, so that no wire goes through a word.
    tips.sort_by_key(|t| matches!(t, Tip::Label(..)));
    let ground = ground.map_or(Tip::Power(drawer.ground.clone()), |g| drawer.tip(g));

    // How far to the left the wire of each symbol goes, by its place.
    let mut outs: Vec<i32> = Vec::new();
    let mut wide = 2 * STEP;
    for (i, t) in tips.iter().enumerate() {
        if let Tip::Power(_) = t {
            let half = width_of(t) / 2;
            let before = i.checked_sub(1).map_or(0, |b| outs[b] * STEP + width_of(&tips[b]) / 2);
            let free = if i == 0 { 2 * STEP } else { before + half + STEP };
            let out = even(free);
            outs.push(out);
            wide = wide.max(out * STEP + half);
        } else {
            wide = wide.max(width_of(t));
        }
    }
    let wide = even(wide.max(2 * STEP + width_of(&ground) / 2)) * STEP;
    let count = tips.len() as i32 + 1;
    let size = pt(wide + BODY * STEP, (6 + 2 * count + 6) * STEP);
    // To the left of the part, as power comes from the left on most pages.
    let ends = design.pins(&design.parts[first.part]).map(|p| p.at);
    let body = Rect::of(ends.collect::<Vec<_>>());
    let near = pt(body.min.x - size.x / 2 - 6 * STEP, body.min.y / 2 + body.max.y / 2);
    let Some(corner) = drawer.rooms[&sheet].place(size, near, first.tip) else {
        return Ok(Fed { left: Some("there is no room on the page"), ..Fed::default() });
    };
    let pin = |i: i32| corner + pt(wide, (6 + 2 * i) * STEP);

    // The symbol of the library has its pins around its middle.
    let middle = pin((count - 1) / 2) + steps(RIGHT, 4);
    drawer.things.push(Thing::Part {
        lib: format!("Connector_Generic:Conn_01x{count:02}"),
        at: middle,
        quarters: 0,
        value: "Power".to_owned(),
        footprint: String::new(),
    });
    for (i, tip) in tips.into_iter().enumerate() {
        let from = pin(i as i32);
        if let Tip::Label(..) = tip {
            drawer.things.push(Thing::Tip { tip, at: from, out: LEFT, ground: false });
            continue;
        }
        let side = from + steps(LEFT, outs[i]);
        let end = pt(side.x, pin(0).y) + steps(UP, 2);
        drawer.things.push(Thing::Wire(vec![from, side, end]));
        drawer.things.push(Thing::Tip { tip, at: end, out: UP, ground: false });
    }
    let from = pin(count - 1);
    if let Tip::Label(..) = ground {
        drawer.things.push(Thing::Tip { tip: ground, at: from, out: LEFT, ground: false });
    } else {
        let side = from + steps(LEFT, 2);
        let end = side + steps(DOWN, 2);
        drawer.things.push(Thing::Wire(vec![from, side, end]));
        drawer.things.push(Thing::Tip { tip: ground, at: end, out: DOWN, ground: true });
    }
    let plan = Plan { sheet, things: drawer.things, joins: drawer.joins, names: drawer.names };
    let parts = carry_out(design, "Add a connector for the power", &nets, &[plan])?;
    Ok(Fed { part: parts.into_iter().next(), is_grounded, left: None, runs, notes })
}
