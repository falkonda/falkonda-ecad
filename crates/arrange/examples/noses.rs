//! Measures how well the place of the board's edge is found, on footprints that draw it themselves:
//! `cargo run --release -p ecad-arrange --example noses -- FOLDER.pretty...`

use ecad_arrange::edge::facing;
use ecad_board::Board;
use ecad_roles::Roles;

fn main() {
    let read = |text: &str| {
        let text = text.replacen("REF**", "J1", 1);
        let text = format!("(kicad_pcb (version 20240108) (generator \"ecad\") {text})");
        let board = Board::parse(text).ok()?;
        let kind = Roles::of(&board).parts.first()?.kind;
        facing(board.footprints.first()?, kind)
    };
    let mut off: Vec<(f64, String)> = Vec::new();
    let mut turned = 0;
    let folders = std::env::args().skip(1).filter_map(|p| std::fs::read_dir(p).ok());
    for path in folders.flatten().filter_map(|e| Some(e.ok()?.path())) {
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let Some(drawn) = read(&text) else { continue };
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        if !drawn.is_drawn {
            println!("{:8.2}  {name}", f64::from(drawn.at) / 1e6);
            continue;
        }
        // The same without the words at the line.
        let bare = ["PCB", "Pcb", "pcb", "Board", "board", "BOARD"].iter().fold(text, |t, w| t.replace(w, "X"));
        let Some(found) = read(&bare).filter(|f| !f.is_drawn) else { continue };
        if found.quarter == drawn.quarter {
            off.push((f64::from(found.at - drawn.at) / 1e6, name));
        } else {
            turned += 1;
        }
    }
    off.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (by, name) in &off {
        println!("off {by:6.2}  {name}");
    }
    let within = |most: f64| off.iter().filter(|o| o.0.abs() <= most).count();
    println!("{} compared, {turned} looked another way; within 0.5 mm {}, 1 mm {}, 2 mm {}, 4 mm {}", off.len(), within(0.5), within(1.0), within(2.0), within(4.0));
}
