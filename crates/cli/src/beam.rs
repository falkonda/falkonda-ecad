//! Antennas that send together: `ecad vna BOARD --beam [ANGLE]`.

use ecad_advice::Advisor;
use ecad_antenna::{Antenna, Array};
use ecad_board::Board;
use ecad_vna::{HEADER, Row, line};
use std::error::Error;

pub struct Asked<'a> {
    pub band: [f64; 2],
    pub step: Option<f64>,
    pub angle: Option<f64>,
    pub picture: Option<&'a str>,
}

pub fn tell(advisor: &Advisor, board: &Board, all: &[&Antenna], array: &Array, asked: &Asked) -> Result<(), Box<dyn Error>> {
    let row = Row::of(advisor, board, all, array, asked.band, asked.step, asked.angle, &mut |_| true)?;
    println!("{}", row.title());
    println!("  {}.", row.head().0);
    row.about().iter().for_each(|l| println!("  {l}"));
    for (w, beams) in row.steered.iter().enumerate() {
        println!("  {}, in degrees:", row.way(w));
        println!("    {HEADER}");
        beams.iter().for_each(|b| println!("    {}", line(b)));
        if let (Some(_), Some(b)) = (asked.angle, beams.last()) {
            println!("  The phase for each antenna, in degrees:");
            row.phases(w, b).iter().for_each(|(name, p)| println!("    {name:8} {p:5.0}"));
        }
        if let Some(path) = asked.picture {
            // The second way of a grid gets a file of its own.
            let path = if w == 0 { path.to_owned() } else { path.strip_suffix(".svg").map_or(format!("{path}-2"), |p| format!("{p}-2.svg")) };
            std::fs::write(&path, row.picture(w))?;
            println!("  Drew {path}");
        }
    }
    println!("  How sure:");
    Row::how_sure().iter().for_each(|l| println!("  {l}"));
    Ok(())
}
