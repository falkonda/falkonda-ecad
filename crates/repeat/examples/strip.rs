//! Takes the circuits with these parts off a board, with their tracks, so that an update from the schematic brings
//! them anew: `strip BOARD OUT.kicad_pcb PART...`

use ecad_board::Board;
use ecad_connect::Network;
use ecad_repeat::{Wiring, circuit_of, circuits, hanging};
use ecad_roles::Roles;
use ecad_sexpr::NodeId;
use ecad_shape::item::Outlines;
use std::collections::HashSet;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let [file, out, names @ ..] = words.as_slice() else { return Err("strip BOARD OUT.kicad_pcb PART...".into()) };
    let mut board = Board::open(file.as_ref())?;
    let gone: Vec<NodeId> = {
        let roles = Roles::of(&board);
        let wiring = Wiring::new(&board, &roles);
        let all = circuits(&wiring);
        let outlines = Outlines::without_rules(&board, 5_000);
        let network = Network::new(&outlines);
        let mut gone: HashSet<NodeId> = HashSet::new();
        for name in names {
            let part = board.footprints.iter().position(|f| f.reference() == name).ok_or("no such part")?;
            let (g, c) = circuit_of(&all, &[part]).ok_or("it is in no circuit that repeats")?;
            let parts: Vec<usize> = all[g][c].all().collect();
            gone.extend(parts.iter().map(|&p| board.footprints[p].node));
            gone.extend(hanging(&network, &parts));
        }
        gone.into_iter().collect()
    };
    board.edit("Strip", |e| e.delete(&gone))?;
    std::fs::write(out, board.doc.write(Default::default()))?;
    Ok(())
}
