//! What each net carries, and how wide its tracks are planned: BOARD
use ecad_autoroute::task::Task;
use ecad_board::Board;
use ecad_intent::Intent;
use ecad_roles::Roles;
use ecad_rules::Rules;
use ecad_shape::Places;

fn main() {
    let board = Board::open(std::env::args().nth(1).unwrap().as_ref()).unwrap();
    let places = Places::new(&board);
    let rules = Rules::load(&board, &places);
    let task = Task::new(&board, &rules, &places);
    let intent = Intent::of(&board, &Roles::of(&board), &rules);
    for (i, net) in task.nets.iter().enumerate().filter(|n| n.1.pins.len() > 1) {
        let it = &intent.nets[i];
        let amps = it.amps.as_ref().map_or("-".into(), |a| format!("{:.2} A {:?}", a.amps, a.from));
        println!("{:24} {:8} {:26} planned {:.2} usual {:.2}", board.nets[i], format!("{:?}", it.kind), amps, net.width[0] / 1e6, task.classes[net.class].width[0] / 1e6);
    }
}
