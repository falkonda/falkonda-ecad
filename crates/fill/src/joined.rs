//! What is connected on a board once its zones are filled as they are now.

use crate::{Refill, pour};
use ecad_board::Board;
use ecad_connect::{Gap, Network, settle_nets};
use ecad_geom::Nm;
use ecad_rules::Rules;
use ecad_shape::Places;
use ecad_shape::item::Outlines;

/// How exactly round shapes are followed.
const MAX_ERROR: Nm = 5_000;

/// The connections that a board still needs once its zones are filled.
pub fn gaps(board: &Board, rules: &Rules) -> Vec<Gap> {
    filled(board, rules).1
}

/// The board with filled zones, and what is not connected then.
pub fn filled(board: &Board, rules: &Rules) -> (Board, Vec<Gap>) {
    let mut board = board.clone();
    settle_nets(&mut board);
    let poured = pour(&Outlines::new(&board, rules), &Places::with_rules(&board, rules), rules);
    Refill::new(&board, poured).show(&mut board);
    let gaps = Network::new(&Outlines::without_rules(&board, MAX_ERROR)).gaps();
    (board, gaps)
}
