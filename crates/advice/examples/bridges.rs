//! Which pads of boards hang on bridges that are too thin for their heat or current, to see how often that is
//! wrong. `cargo run --release -p ecad-advice --example bridges -- [--fix] BOARDS`. With `--fix` it also makes the
//! changes that are offered, fills the areas again and looks once more.

use ecad_advice::Advisor;
use ecad_board::Board;
use ecad_guide::{Change, Tip};
use ecad_rules::Rules;
use ecad_shape::Places;

fn tips(board: &Board) -> Vec<Tip> {
    let all = Advisor::new(board, &Rules::load(board, &Places::new(board))).tracks(board);
    all.into_iter().filter(|t| t.key == "thin-bridges").collect()
}

fn filled(mut board: Board) -> Result<Board, ecad_board::EditError> {
    let poured = ecad_fill::refill(board.clone());
    board.edit("Fill zones", |e| poured.store(e))?;
    Ok(board)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let fixes = std::env::args().any(|a| a == "--fix");
    for path in std::env::args().skip(1).filter(|a| a != "--fix") {
        let Ok(board) = Board::open(path.as_ref()) else { continue };
        let mut board = filled(board)?;
        let before = tips(&board);
        println!("{path}: {}", before.len());
        before.iter().for_each(|t| println!("  {}. {}", t.title, t.says));
        for fix in before.iter().filter_map(|t| t.fix.as_ref()).filter(|_| fixes) {
            let Change::Board(change) = &fix.change else { continue };
            board.edit("Bridges", |e| change(e))?;
        }
        if fixes && !before.is_empty() {
            board = filled(board)?;
            println!("  then: {}", tips(&board).len());
        }
    }
    Ok(())
}
