# Sound of the running board

Goal: loudspeakers and buzzers are heard as from the real board, through the loudspeakers of the computer, without setup. See [board-simulation](board-simulation.md).

## State
- `crates/bench/src/sounder.rs`: which parts make sound, by their reference (`LS`, `SPK`, `BZ`), names and footprint: loudspeakers (the value tells the ohms, else 8), buzzers that need a tone, buzzers with a tone of their own (TMB12A05, "Active buzzer 12V"), and those whose name doesn't say which: they take both, a tone or only the voltage, and the list says so.
- `crates/bench/src/live/sound.rs`: makes 48,000 samples a second for each. In the circuit a sample is the mean of the voltage at the part over its time. A buzzer is loudest at its own frequency (2.7 kHz, with a crystal 4 kHz, unless the value says another). `Live::heard` gives what was played since the last time, `together` mixes it.
- `crates/chips/src/sound.rs`: chips that take sound as numbers (I²S): MAX98357A and B with the side and gain that its pins say, its limits, its current; PCM5100 to 5102 and UDA1334 as "line out".
- The ESP32-C6 sends sound by its I²S and DMA (`crates/mcu/src/esp/parts/sound.rs`): two places of 8 to 32 bits, as master.
- `crates/player`: plays through the computer. On Linux it speaks to PulseAudio or PipeWire itself (crate `pulseaudio`, only Rust, nothing to install for building), on Windows and macOS by `cpal`. The part for Windows was compiled, never heard.
- Window: section "Sound" with volume, silence and what each part does (`crates/app/src/live/sound.rs`), waves beside the part on the board. The volume is kept in the preferences. Command: table "Sound", `--sound FILE.wav`.

## Principles
- Sound over I²S goes to the chip in pieces of 16 frames, without its 2.8 million edges a second (`Stop::Tones`, `World::play`), if all on the wires can do with that and no probe is there. Else each edge is made. Both give the same samples, a test compares them.
- What comes out of a digital amplifier isn't switched in the circuit: its outputs stand at half the supply, and its current follows from the power into the loudspeaker. With a probe at an output the circuit follows each sample, which is slow.
- A board that is slower than real time sounds lower, as a record that turns too slowly, instead of being torn. The window says so.
- How loud things are among each other isn't true: a real buzzer would be 20 dB below a loudspeaker with 1 W and hardly be heard here.
- The amplifier warns, as its sheet does, of rates other than 8, 16, 32, 44.1, 48, 88.2 and 96 kHz, and is silent with other than 32, 48 or 64 clocks for each frame.

## How it is checked
- `crates/bench/tests/sound.rs`: a 555 with a buzzer against its formula, a buzzer with its own tone the right and the wrong way round, an ESP32-C6 with a program for its I²S, the amplifier at both sides, left and right, and the same with edges.
- `crates/chips/src/sound.rs`: 3.2 W into 4 Ω and 1.8 W into 8 Ω at 5 V with a tenth of distortion, as its sheet says. Its figures are from memory, nobody has compared them with the sheet since.
- The player: example `tone` with a PulseAudio that records what it plays: 439.8 Hz for 440 Hz, without gaps. The window, too.
- Doom with its music at 32 kHz: 1.40 times real time, 1.46 without. A melody from MicroPython with a buzzer behind a transistor: 3.9 times, each note right.

## Open
- Microphones over I²S, sound as quick pulses (PDM), sound by the clock of another chip, more than two places in a frame.
- Amplifiers for analog sound (LM386, PAM8403, PAM8302) and what follows a converter; codecs that are set up by I²C (ES8311, WM8960, SGTL5000).
- STM32 and ATmega have no I²S here. Buzzers at their pins work.
