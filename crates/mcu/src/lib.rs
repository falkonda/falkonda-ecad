//! Processors that run their real program, cycle by cycle, beside a circuit.

mod arm;
mod avr;
pub mod ccmp;
mod chip;
mod esp;
mod load;
mod meter;
mod pico;

pub use arm::{Arm, Fault, Stm32};
pub use avr::{Avr, Message, Model, Pin, Place, Reference, Source, Stop, Tones};
pub use chip::{Chip, Core, Facts, Kept, Leg};
pub use esp::{Esp, Frame, EspKept, EspKind};
pub use pico::{Pico, PicoKept};
pub use load::{Firmware, Trouble, open, read};
