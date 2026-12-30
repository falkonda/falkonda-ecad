//! Areas for supplies on boards that are routed already: `pools BOARD OUT`.

use ecad_board::Board;
use ecad_finish::add_supply_areas;
use ecad_rules::Rules;
use ecad_shape::Places;
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let [_, from, to] = &std::env::args().collect::<Vec<_>>()[..] else { return Err("pools BOARD OUT".into()) };
    let mut board = Board::open(Path::new(from))?;
    let poured = ecad_fill::refill(board.clone());
    board.edit("Fill zones", |e| poured.store(e))?;
    let start = std::time::Instant::now();
    let rules = Rules::load(&board, &Places::new(&board));
    let count = add_supply_areas(&mut board, &rules, None)?.len();
    println!("{count} areas in {:.1} s", start.elapsed().as_secs_f32());
    std::fs::write(to, board.doc.write(Default::default()))?;
    Ok(())
}
