# Better pins for the processor

Crate `ecad-pins`, command `ecad pins`, page "Better pins for the processor" (`crates/app/src/pins.rs`).

- `uses.rs` says what each pin is for: a function chosen in the schematic, a line of an interface (`ecad_helper::join::links`), or from what hangs on the net. What it can't tell stays (`Kept`, `sure: false`), and a person may set it free. A wrong pin costs a board, a kept one only a longer track.
- `skill.rs` says what each pin can be, only for families that were looked up. STM32 comes from the functions that KiCad's symbols list, the others from `join/mux.rs`.
- `choose.rs` swaps at random and cools down, with fixed seeds, so the result is the same each time. Cost: straight length, 5 mm for a crossing, the part of the line below the chip once more, 1.5 mm for each changed pin. Moves that bring nothing go back at the end.
- `draw.rs` changes the page. A name at a pin gets another text; a wire to something else becomes a name at both ends. Then all nets are compared with what they should be, and if anything else changed, nothing is done.
- The board follows through `ecad_update`. Tracks of nets that move are taken away first, as they would lead to the wrong pin. Nets with tracks don't move unless asked.

## Traps
- STM32F1 moves all lines of an interface or a timer together, so those stay there.
- STM32 can watch only one pin of each number for interrupts. RP2040 has one pulse channel for pins 16 apart.
- An interface moves to another one of its kind (I2C0 to I2C1) only on RP2040 and RP2350, where they are alike.
- Pins PC13 to PC15 of an STM32 are too weak to switch much. P0.09 and P0.10 of an nRF52 are the NFC antenna at first.
- Nets with 5 V on a chip with 3.3 V stay, as not every pin stands that.

## Where the numbers are from
Read on 2026-12-28.
- docs.espressif.com, ESP-IDF, GPIO of the ESP32-C6: converter on 0 to 6, USB on 12 and 13, memory on 24 to 30.
- docs.espressif.com, hardware design guidelines of the ESP32-C6: 8, 9, 15, MTMS (4) and MTDI (5) decide how it starts, 16 and 17 load the program.
- docs.nordicsemi.com and infocenter.nordicsemi.com, pin assignments of nRF52840 and nRF52832: pins for slow signals only.

## Checked
A display board with an STM32F103 (not in this repository): 5 of its nets move, crossings of straight lines go from 22 to 7. The
autorouter then needs 309 mm instead of 345, and 14 vias for signals instead of 20. KiCad 11.0.0-rc1 finds no difference between board and
schematic afterwards, and nothing that wasn't there before.

## Not done
- STM32F1: moving a whole interface to its other set of pins. Another interface of the same kind on other STM32.
- Whether two pulses share one timer channel on an STM32.
- FPGAs, resistor arrays, gates. Pins between pages of one chip move only within a page.
- Placement and pins chosen together, in turns.
