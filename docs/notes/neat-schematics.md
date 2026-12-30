# Neat schematics

Base: hierarchical blocks, plus views on top. Order: tidy-up, one signal through the design, chip helper, join whole interfaces, mistakes while drawing, own blocks, ready blocks with calculated values.

## State, 2026-12-25
- `ecad-neat` (PR 64): `tidy(&mut design, sheet)`; `ecad tidy SCHEMATIC [--try]`; Shift T in the window.
- `ecad-trace` (PR 73): one signal through all sheets. 
- `ecad-helper` (PR 98): parts a chip needs, with value, reason, how sure, source. `Helper::built_in().missing(design, nets, among)`, then `ecad_helper::add(design, &advice)` (one undo step). `ecad around SCHEMATIC [CHIP...] [--add]`. Not in the window yet.
- Whole interfaces (PR 106): `ecad_helper::join::{links, connect}`, `ecad join SCHEMATIC CHIP CHIP [INTERFACE] [--add]`. Pin tables for ESP32-C6/H2/P4 are missing.
- Mistakes (PR 110): `join::slips` (swapped lines, missing I2C pull-ups, too high levels), `ecad mistakes SCHEMATIC`. Speaks up in 7 of 305 finished designs.
- Plugs of batteries (`join/battery.rs`): the battery fits into another socket with the same keyed plug, or a swapped one reaches a chip with no diode or transistor in between. The transistors of a cell guard such as the DW01 do not count, as they conduct backwards. Pin headers and screw terminals are left out. Speaks up once in 53 finished designs (KiCad's demos), and rightly.
- Not done: surge protectors that clamp above what the chip behind them stands. Our figures have the voltage that a chip is made for, not the one that destroys it, so nearly every USB board would get a false alarm.
- The downloaded designs hold many copies: count each design once before naming a number.

## Chip helper
- Counts from 168 open GitLab designs (`crates/helper/data/`), plus rules in `rules.rs`, weighed by a small fitted model. Only designs with an open licence are counted, each is credited, nothing is copied.
- Learning and measuring again: example `measure` (folder of projects, then `--` and test files; env `OUT` writes the table). The downloaded designs are not kept.
- Measured on 35 KiCad demos with supporting parts removed: at 50% sure or more, 27% come back and 64% of offers are right; at 80%, 16% and 79%. Supply capacitors are best, much else is a choice of the designer.
- KiCad 11: 333 parts added to the demos, no old net changed, none left loose.
- **A supply without any capacitor always wants one** (`bare_supplies`), whatever was counted, unless the chip is a regulator or a plug: a 555, a 74HC595 and an ESP32 module got none before. On KiCad's demos that adds 6 offers in all. A store above 100 uF found in a counted design is that board's business, so 10 uF is offered instead.
- ESP32: `EN` gets 10 k and 1 uF, which its maker asks for (rule of its own in `rules.rs`).
- Ground pins at the side of a chip get their symbol too, if no other pin needs that room (`ground_beside`). A supply whose name is a power symbol of the library (`3V3` is `+3V3`) gets that symbol instead of a made-up label, if its pins stand side by side at the top. The name of the chip moves away if the symbol lies on it.
- **Supply pins of a processor that its maker wants on one supply go together** while nothing is on them (`Chip::main_supply`): AVCC with VCC, AVDD and VDDA with VDD, VBAT of an STM32 with VDD, and those of the RP2040 (IOVDD from outside, DVDD from its own regulator). Only symbols of libraries `MCU_*`, as converters with an analog and a digital supply may well want two. Such a supply gets one small capacitor for each pin, at most 8.
- `VSS` beside a `GND` and without a `VDD` or `VCC` is the supply for the logic of a driver, such as the L298 (`Pin::is_logic`), and is named VLOGIC, as every `VSS` on a board is taken for ground.
- Crystals without a value from the counted designs get the one of the maker's own boards (`usual_clock`).
- `ecad_helper::feed` draws one connector for all supplies that nothing feeds and for ground, `ecad feed FILE --add` and "Connect the power" in the window. Which pins those are says `ecad_guide::unfed_pins`. An open supply pin counts if nothing else is fed yet and no regulator is there, or if a regulator is there whose voltage fits the chip.
- **A chip beside a regulator runs from it** (`rail.rs`), in whichever order they are placed, and the message says so ("U2 runs from U1 (3.3 V)"). `ecad_roles::supply` knows the voltage of a regulator from its value or name (`volts_of_name`, also used by the simulation) and the range of a chip by family (`takes`: from data sheets, the narrower one where a family has several; an ATmega328 counts with its usual 16 MHz crystal, so 3.3 V is too little). Joined only if exactly one regulator fits. If none fits, or the chip is not in the table, nothing is joined and the reason is said (`Source::why_not`). Never add a guessed range: a wrong one burns a chip.
- The output gets the symbol of its voltage (`+3V3`) if that name is free. A supply that had a name of its own before the regulator came gives it to the output; with several of them, symbols and labels that this crate drew are replaced, as two names on one net are a mistake (`settle`, `rename`).
- "Draw what a chip needs" takes the whole chip if a click met only one of its pins or their names, as happens on a small chip.
- Parts so close that the names of one lie on the wires of the other: "Connect the power" says that there is no room and leaves that chip off the connector.
- **Two regulators**: of those that fit, a chip takes the one that most other chips run from, as signals between them need one voltage, else the lowest; the message names the other ("though U1 (5 V) fits too"). A linear regulator runs from another one that makes 1.3 to 3.3 V more, at most 6 V, as small ones break above that.
- **Memory of an RP2040 or RP2350** (`memory.rs`): tip `no-memory` and "Add its memory", also in `ecad around --add`: a W25Q32JVSS on all QSPI lines, on the supply of the processor, with its parts, in one step to undo (`Design::as_one` makes one step of several).
- Not there: chips behind a ferrite, a sheet of its own for the power with local labels.
- Checked by `crates/helper/tests/rail.rs` with 14 pairs of library parts in both orders and 5 that must stay apart, and by example `put` on 36 KiCad demos: no wrong connection, no supply of a finished design joined.

## Own blocks (PR 117, crate `ecad-blocks`)
- `make(design, sheet, &nodes, title)`, `put(design, sheet, page, title, near)`, `Shelf::{usual, list, keep, put}` (folder in the form of KiCad's design blocks). Each one undo step; refused if a connection would change. `ecad block SCHEMATIC make|again|keep|put`.
- `EditAll::add_page` adds a page; undo leaves it in `Design::pages`, so saving must skip pages where `Design::is_used` is false.
- 35 demos: 134 of 139 blocks made, 5 refused as the page is full; KiCad 11: no net changed. Check again with example `carve` (env `AGAIN` also uses each twice).
- A block that is kept takes its finished layout along: [reuse-layouts](reuse-layouts.md).
- Not there: taking a block apart (only undo).

## Ready blocks (PR 120, `ecad_blocks::ready`)
- `usb_c`, `supply`, then `add`. `ecad block SCHEMATIC ready usb-c|supply ...`. Chip numbers are in `ready/chips.rs`, all from datasheets (AP2112K; AP63200/203/205). A new chip is a new entry there.
- Unconfirmed: USB's 10 uF limit on VBUS (the specification could not be read here); the page says so. Not built or measured in real life. No step-up converters.

## Rules that came out of testing
- A tidy-up must never change a connection. Our own netlist is not enough as a check: wires of two nets that overlap count as apart for us, but KiCad joins them on opening. `touch.rs` checks that; also compare netlists exported by KiCad 11 before and after.
- Our score for faults is our own measure, so don't tell people pages are "better than the engineers'".

## How tidy is checked
- `--example tidy -- [-o FOLDER] FILES`: faults before and after. 35 demos: all netlists the same in KiCad 11.
- `--example shake`: drags parts about, tidies, compares: 622 as drawn, 5653 shaken, 518 tidied.
- Buses stay where they are; pages with rule areas change little.
