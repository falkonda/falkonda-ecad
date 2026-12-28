use ecad_board::Board;
use std::path::Path;
use std::process::ExitCode;

/// `ecad factory BOARD [NAME]`: who can make what is on a board, where not, and what costs more. Fails if the
/// factory that was asked for can't make it, or without a name if none can.
pub fn run(path: &str, name: Option<&str>) -> crate::Outcome {
    let mut board = Board::open(Path::new(path))?;
    ecad_connect::settle_nets(&mut board);
    let mut all = ecad_finish::suits(&board)?;
    if let Some(name) = name {
        let names: Vec<_> = all.iter().map(|s| s.factory.name).collect();
        all.retain(|s| s.factory.name.eq_ignore_ascii_case(name));
        if all.is_empty() {
            return Err(format!("known are {}, not {name}", names.join(", ")).into());
        }
    }
    for s in &all {
        println!("{}: {}", s.factory.name, s.word());
        s.no.iter().for_each(|p| println!("  outside: {}", p.text));
        s.dearer.iter().for_each(|p| println!("  costs more: {}", p.text));
    }
    if let Some(s) = all.first() {
        println!("From their own pages, read on {}. Limits and prices change, so look there before you order.", s.factory.read);
    }
    let can = all.iter().any(ecad_finish::Suits::can);
    Ok(if can { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}
