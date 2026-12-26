//! Plays a tone for a few seconds, to hear whether there is a way to the loudspeakers: `tone 440 3`.

use ecad_player::{Player, RATE};
use std::f64::consts::TAU;
use std::time::{Duration, Instant};

fn main() {
    let mut numbers = std::env::args().skip(1).filter_map(|a| a.parse::<f64>().ok());
    let (hertz, seconds) = (numbers.next().unwrap_or(440.0), numbers.next().unwrap_or(3.0));
    let mut player = Player::new(0.5);
    let (begun, mut made) = (Instant::now(), 0u32);
    while begun.elapsed().as_secs_f64() < seconds {
        std::thread::sleep(Duration::from_millis(16));
        let until = (begun.elapsed().as_secs_f64() * f64::from(RATE)) as u32;
        let of = |i: u32| (TAU * hertz * f64::from(i) / f64::from(RATE)).sin() as f32;
        player.push(&(made..until).map(|i| [of(i); 2]).collect::<Vec<_>>(), 1.0);
        made = until;
        if let Some(why) = player.trouble() {
            return eprintln!("No sound: {why}");
        }
    }
}
