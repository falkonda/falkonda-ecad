# Supply areas on inner layers, and sizes by the finest chip

`share.rs`, `ground.rs` and `fine.rs` of `ecad-finish`. Both work by themselves whenever a board is placed or routed.

## Several supplies on one layer (`share.rs`)
- Only below chips with a field of pins (`ecad_stackup::fields`), and only for supplies with at least two pins there. Before, one supply took the whole layer and the others were left to tracks.
- The area is a raster. Each supply gets a way from pin to pin, beginning with the one with the most pins, that keeps off the pins of all others, also of those still to come. Then all grow at the same speed until they meet. What stays free goes to the supply that had the layer.
- A supply that finds no way on one layer is tried on the next.
- `thin` takes the gap and the thinnest copper from the distance of the pins (0.1 to 0.25 mm). With KiCad's usual 0.25 mm nothing gets through between vias 1 mm apart.
- Checked on an oscilloscope of 1,200 parts with a 676-pin FPGA and four memories: 15 areas in 0.5 s, each of 398 supply pins finds its copper; KiCad 11 finds no short.
- See it alone: `cargo run --release -p ecad-finish --example areas BOARD OUT`.

## Sizes (`fine.rs`)
- `fit_chips` takes gap, track and via from the closest pins on a board without copper and says why. Sizes that a person chose stay.
- Trap: with 0.6 mm vias and gaps of 0.2 mm not one line of the memories left the chip; with 0.45 mm and 0.1 mm all 224 did.
- Capacitors on the back of such a chip must stand between its vias, not on their places. If they don't, the supply pins can't be led down at all. Placement doesn't do this yet.

## A new file keeps its rules
- KiCad holds sizes, classes and rules beside the board (`.kicad_pro`, `.kicad_dru`). `bring` copies them when a board is written under a new name, else the next step starts with the usual sizes.

## Next
- Areas for supplies that have many pins outside such chips; width by the current; capacitors on the raster of the pins.
