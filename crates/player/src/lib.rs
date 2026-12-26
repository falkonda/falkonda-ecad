//! Plays sound that comes about as fast as it is heard, as that of a running board does. On Linux it
//! talks to PulseAudio or PipeWire by itself, so that nothing has to be installed to build it.
//!
//! What runs slower than real time sounds lower, as a record does that turns too slowly, instead of
//! being torn into pieces.

mod out;
mod stream;

pub use stream::RATE;

use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use stream::Stream;

/// A way to the loudspeakers of this computer. It ends when this is dropped.
pub struct Player {
    stream: Arc<Mutex<Stream>>,
    /// Its end tells the thread to stop.
    _keeps: Sender<()>,
    news: Receiver<Result<(), String>>,
    trouble: Option<String>,
}

impl Player {
    /// Begins to look for the loudspeakers, without waiting for them.
    pub fn new(volume: f32) -> Player {
        let stream = Arc::new(Mutex::new(Stream::new(volume)));
        let (keeps, ends) = channel::<()>();
        let (tell, news) = channel();
        let own = stream.clone();
        std::thread::spawn(move || {
            let fill = move |out: &mut [[f32; 2]], rate| {
                own.lock().unwrap_or_else(PoisonError::into_inner).pull(out, rate);
            };
            out::play(fill, &tell, &ends);
        });
        Player { stream, _keeps: keeps, news, trouble: None }
    }

    /// Takes what comes next, [`RATE`] a second, from -1 to 1 for each side. `pace` says how fast it
    /// comes: 1 as fast as it is heard, 0.5 half as fast.
    pub fn push(&self, samples: &[[f32; 2]], pace: f64) {
        self.stream.lock().unwrap_or_else(PoisonError::into_inner).push(samples, pace);
    }

    /// From 0 to 1.
    pub fn set_volume(&self, volume: f32) {
        self.stream.lock().unwrap_or_else(PoisonError::into_inner).volume = volume;
    }

    /// Why nothing can be heard, if so.
    pub fn trouble(&mut self) -> Option<&str> {
        match self.news.try_recv() {
            Ok(Ok(())) => self.trouble = None,
            Ok(Err(why)) => self.trouble = Some(why),
            Err(TryRecvError::Empty | TryRecvError::Disconnected) => {}
        }
        self.trouble.as_deref()
    }
}
