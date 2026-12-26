//! Takes the copper areas of a board away and lays our own, to see how the supplies share its layers.
//!
//!     areas BOARD OUT.kicad_pcb

use ecad_board::Board;
use ecad_roles::{Drawn, Roles};
use std::error::Error;
use std::path::Path;
use std::time::Instant;

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [from, to] = args.as_slice() else { return Err("usage: areas BOARD OUT.kicad_pcb".into()) };
    let mut board = Board::open(Path::new(from))?;
    let old: Vec<_> = board.zones.iter().filter(|z| z.keepout.is_none()).map(|z| z.node).collect();
    board.edit("Take the areas off", |e| e.delete(&old))?;
    let roles = Roles::with_hints(&board, &Drawn::default());
    let start = Instant::now();
    ecad_finish::add_ground(&mut board, &roles)?;
    println!("{} areas in {:.1} s", board.zones.len(), start.elapsed().as_secs_f64());
    let poured = ecad_fill::refill(board.clone());
    board.edit("Fill zones", |e| poured.store(e))?;
    for zone in &board.zones {
        let copper: f64 = zone.fills.iter().map(|f| ecad_poly::ring_area(f.outline.points()).abs()).sum();
        println!("  {} on {:?}, {} corners, {:.0} mm2", board.nets[zone.net.0 as usize], zone.layers, zone.outline.iter().map(|c| c.points().len()).sum::<usize>(), copper / 1e12);
    }
    std::fs::write(to, board.doc.write(Default::default()))?;
    Ok(())
}
