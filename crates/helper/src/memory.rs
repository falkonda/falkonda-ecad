//! A processor that keeps its program in a chip beside it, such as the RP2040, gets that chip.

use crate::place::{Drawer, Plan, carry_out, symbol};
use crate::room::{Room, STEP};
use crate::{Helper, join};
use ecad_edit::EditError;
use ecad_geom::{Rect, pt};
use ecad_schematic::{Design, Nets, Renumber};

/// 4 MB, of the family that is usual beside these processors, in a package that can be soldered by hand.
const FLASH: (&str, &str) = ("Memory_Flash", "W25Q32JVSS");

/// Draws the memory for the program of a processor: beside it, joined over all lines, on the same supply, and
/// with the parts it needs. One step to undo. Gives its reference.
pub fn add_memory(design: &mut Design, part: usize) -> Result<String, EditError> {
    design.as_one("Add the memory for the program", |design| {
        let unfit = || EditError::Stopped;
        let doc = symbol(FLASH.0, FLASH.1).ok_or_else(unfit)?;
        let sheet = design.parts.get(part).ok_or_else(unfit)?.sheet;
        let page = design.sheets[sheet].page;
        let of_chip = Rect::of(design.pins(&design.parts[part]).map(|p| p.at));
        let bus: Vec<_> = design.pins(&design.parts[part]).filter(|p| p.name.contains("QSPI")).map(|p| p.at).collect();
        let first = *bus.first().ok_or_else(unfit)?;
        // With room for the names of its lines on both sides, and for its symbols.
        let size = pt(56 * STEP, 28 * STEP);
        let is_left = first.x < of_chip.min.x / 2 + of_chip.max.x / 2;
        let near = pt(if is_left { of_chip.min.x - 40 * STEP } else { of_chip.max.x + 40 * STEP }, first.y);
        let corner = Room::new(design, sheet).place(size, near, first).ok_or_else(unfit)?;
        let at = corner + pt(28 * STEP, 14 * STEP);
        let node = design.edit_all("Add a memory", |all| {
            let node = all.page(page).add_symbol(&doc, &format!("{}:{}", FLASH.0, FLASH.1), at, 1)?;
            all.number_symbols(page, &[node], Renumber::New)?;
            ecad_scene::place_fields(all, page, &[node], false)?;
            Ok(node)
        })?;
        let is_new = |p: &ecad_schematic::Part| p.sheet == sheet && design.symbol(p).node == node;
        let memory = design.parts.iter().position(is_new).ok_or_else(unfit)?;
        // The new part can stand before the others in the list.
        let reference = design.parts[memory].reference.clone();
        let chip = if memory <= part { part + 1 } else { part };

        let nets = Nets::new(design);
        let links = join::links(design, &nets, chip, memory);
        let link = links.into_iter().find(|l| l.bus == join::Bus::Qspi).ok_or_else(unfit)?;
        join::connect(design, &link)?;

        let nets = Nets::new(design);
        let mut drawer = Drawer::new(design, &nets);
        drawer.rooms.insert(sheet, Room::new(design, sheet));
        let supply = |drawer: &Drawer, part: usize, names: &[&str]| {
            let own = drawer.view.chips.iter().find(|c| c.units.contains(&part))?;
            let pin = own.pins.iter().find(|p| names.contains(&p.name.as_str()))?;
            drawer.pin_of(own.part, &pin.number)
        };
        let from = supply(&drawer, chip, &["IOVDD", "QSPI_IOVDD"]).ok_or_else(unfit)?;
        let to = supply(&drawer, memory, &["VCC"]).ok_or_else(unfit)?;
        if !drawer.share(from, to) {
            return Err(unfit());
        }
        drawer.ground_pins(memory);
        let plan = Plan { sheet, things: drawer.things, joins: drawer.joins, names: drawer.names };
        carry_out(design, "Connect the memory", &nets, &[plan])?;

        let nets = Nets::new(design);
        let needs = Helper::built_in().missing(design, &nets, Some(&[memory]));
        let likely: Vec<_> = needs.into_iter().filter(|a| a.is_likely()).collect();
        crate::add(design, &likely)?;
        Ok(reference)
    })
}
