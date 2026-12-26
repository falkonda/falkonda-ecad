//! Which chips of boards would be better the other way round, as if they had no tracks yet. On
//! boards that people finished these are nearly all false alarms, so there should be few.
//! `cargo run --release -p ecad-advice --example turned -- [--wrong] BOARDS`. With `--wrong` every
//! other chip is turned round before, and most of them should be found.

use ecad_advice::Advisor;
use ecad_board::Board;
use ecad_geom::{Angle, Rect, pt};
use ecad_roles::Roles;
use ecad_rules::{NoShapes, Rules};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let wrong = std::env::args().any(|a| a == "--wrong");
    for path in std::env::args().skip(1).filter(|a| a != "--wrong") {
        let Ok(mut board) = Board::parse(std::fs::read_to_string(&path)?) else { continue };
        let tracks = board.tracks.iter().map(|t| t.node).chain(board.vias.iter().map(|v| v.node));
        let copper: Vec<_> = tracks.chain(board.zones.iter().map(|z| z.node)).collect();
        board.edit("Bare", |e| e.delete(&copper))?;
        let roles = Roles::of(&board);
        let chips = board.footprints.iter().zip(&roles.parts).filter(|(_, p)| p.kind.is_chip());
        let around = |f: &ecad_board::Footprint| Rect::of(f.pads.iter().map(|p| p.position));
        let chips: Vec<_> = chips.map(|(f, _)| (f.node, around(f))).step_by(2).filter(|_| wrong).collect();
        board.edit("Wrong", |e| {
            let middle = |r: &Rect| pt((r.min.x + r.max.x) / 2, (r.min.y + r.max.y) / 2);
            chips.iter().try_for_each(|(node, r)| e.rotate(&[*node], middle(r), Angle(180.0)))
        })?;
        let tips = Advisor::new(&board, &Rules::load(&board, &NoShapes)).places(&board);
        let tips: Vec<_> = tips.iter().filter(|t| t.key == "turned-chip").collect();
        println!("{} told, {} were turned, of {} parts: {path}", tips.len(), chips.len(), board.footprints.len());
        tips.iter().for_each(|t| println!("    {}. {}", t.title, t.says));
    }
    Ok(())
}
