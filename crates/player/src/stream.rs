//! What lies between the board, which makes sound in pieces, and the loudspeakers, which want it evenly.

use std::collections::VecDeque;

/// Samples in a second.
pub const RATE: u32 = 48_000;
/// So much is kept ready, in samples: 50 ms.
const READY: f64 = 2400.0;
/// What is older than this is dropped, so that sound never comes long after what makes it.
const MOST: usize = 9600;
/// Below this pace nothing is played, as nobody could hear it.
const LEAST: f64 = 0.02;
/// How much of itself the volume moves in a sample.
const TURNS: f32 = 1.0 / 480.0;

#[derive(Debug)]
pub(crate) struct Stream {
    samples: VecDeque<[f32; 2]>,
    /// The place between the first two samples that is played now.
    at: f64,
    pace: f64,
    /// It waits until enough is there.
    waits: bool,
    pub volume: f32,
    /// The volume that is reached, and what was played last.
    now: f32,
    last: [f32; 2],
}

impl Stream {
    pub fn new(volume: f32) -> Stream {
        Stream { samples: VecDeque::new(), at: 0.0, pace: 1.0, waits: true, volume, now: volume, last: [0.0; 2] }
    }

    pub fn push(&mut self, samples: &[[f32; 2]], pace: f64) {
        self.pace = if (pace - 1.0).abs() < 0.005 { 1.0 } else { pace.min(1.0) };
        if self.pace < LEAST {
            self.samples.clear();
            self.waits = true;
            return;
        }
        self.samples.extend(samples);
        if self.samples.len() > MOST {
            let old = self.samples.len() - READY as usize;
            self.samples.drain(..old);
        }
    }

    /// Gives what is heard next, so many samples a second.
    pub fn pull(&mut self, out: &mut [[f32; 2]], rate: u32) {
        let there = self.samples.len() as f64;
        if self.waits && there >= READY * self.pace {
            self.waits = false;
            // Whatever piled up while nobody listened.
            let old = there - READY * self.pace;
            self.samples.drain(..old as usize);
        }
        let there = self.samples.len() as f64;
        // A bit faster if much is there, and a bit slower if little is. Half a per cent isn't heard.
        let goal = READY * self.pace;
        let most = if self.pace == 1.0 { 0.005 } else { 0.03 };
        let step = self.pace * f64::from(RATE) / f64::from(rate) * (1.0 + ((there - goal) / goal * 0.02).clamp(-most, most));
        for place in out {
            if self.samples.len() < 2 {
                self.waits = true;
            }
            if self.waits {
                // Fades out, as a jump is heard as a click.
                self.last = self.last.map(|v| v * 0.99);
            } else {
                let (a, b) = (self.samples[0], self.samples[1]);
                let part = self.at as f32;
                let goal = [0, 1].map(|s| a[s] + (b[s] - a[s]) * part);
                self.last = goal;
                self.at += step;
                while self.at >= 1.0 && !self.samples.is_empty() {
                    self.samples.pop_front();
                    self.at -= 1.0;
                }
            }
            self.now += (self.volume - self.now).clamp(-TURNS, TURNS);
            // Ears hear the square of it as even steps.
            *place = self.last.map(|v| (v * self.now * self.now).clamp(-1.0, 1.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    /// Plays a tone that is made in pieces of a sixtieth of a second and wanted in others.
    fn plays(hertz: f64, pace: f64, seconds: f64) -> Vec<f32> {
        let mut stream = Stream::new(1.0);
        let (mut made, mut played) = (0u32, 0usize);
        let mut out = Vec::new();
        for k in 1..=(seconds * 240.0) as usize {
            if k % 4 == 0 {
                let until = (f64::from(k as u32) / 240.0 * pace * f64::from(RATE)) as u32;
                let of = |i: u32| (TAU * hertz * f64::from(i) / f64::from(RATE)).sin() as f32;
                let piece: Vec<_> = (made..until).map(|i| [of(i); 2]).collect();
                made = until;
                stream.push(&piece, pace);
            }
            if k % 5 == 0 {
                let mut piece = [[0.0; 2]; 1000];
                stream.pull(&mut piece, RATE);
                played += 1;
                out.extend(piece.map(|p| p[0]));
            }
        }
        assert_eq!(out.len(), played * 1000);
        out
    }

    fn rises(wave: &[f32]) -> f64 {
        wave.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f64
    }

    #[test]
    fn a_tone_stays_whole() {
        let out = plays(1000.0, 1.0, 3.0);
        let own = &out[48_000..];
        let hertz = rises(own) * f64::from(RATE) / own.len() as f64;
        assert!((hertz - 1000.0).abs() < 6.0, "{hertz}");
        // Never quicker from sample to sample than the tone itself.
        let most = own.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(most < 0.133, "{most}");
    }

    #[test]
    fn a_slow_board_sounds_lower_and_whole() {
        let out = plays(1000.0, 0.5, 4.0);
        let own = &out[96_000..];
        let hertz = rises(own) * f64::from(RATE) / own.len() as f64;
        assert!((hertz - 500.0).abs() < 15.0, "{hertz}");
        let most = own.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(most < 0.075, "{most}");
    }

    #[test]
    fn nothing_piles_up_and_the_volume_is_heard() {
        let mut stream = Stream::new(0.5);
        for _ in 0..100 {
            stream.push(&[[0.8; 2]; 4800], 1.0);
        }
        assert!(stream.samples.len() <= MOST);
        let mut out = [[0.0; 2]; 480];
        stream.pull(&mut out, RATE);
        assert!((out[100][0] - 0.2).abs() < 1e-6);
        stream.volume = 0.0;
        stream.pull(&mut out, RATE);
        stream.pull(&mut out, RATE);
        assert_eq!(out[400], [0.0; 2]);
        // What stands still is silent.
        stream.push(&[[0.8; 2]; 4800], 0.0);
        assert!(stream.samples.is_empty());
    }
}
