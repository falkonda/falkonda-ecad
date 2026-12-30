# Places and heights a person decides
A person says where a part has to be, or how tall parts may be. The rest is placed around that. Nothing here
is overridden: what can't be kept is an error in the check, with the reason.

## State (2026-12-26)
- **Wish** (`arrange/src/wish.rs`): the field `Placement` of a part, in the schematic or on the board, so KiCad keeps it. A spot (`left edge`, `left edge 12`, `middle`, `at 10 5`), a side (`front`, `back`) and an angle (`turned 45`), each on its own or together. Numbers are millimetres from the upper left corner of the board's box; those of `at` go to the origin of the footprint, often pin 1. On a round board that corner is not on the board.
- **Heights** (`arrange/src/tall.rs`): for a side by the project's text variables `MAX_HEIGHT_FRONT` and `MAX_HEIGHT_BACK`, for an area by a rule area with a name such as `max 5 mm`. A part too tall for one side goes to the other one if it fits there, else it is placed as if there were no limit, and the check says so.
- **How tall a part is** (`space/src/heights.rs`): its field `Height`, else its 3D model, else the body we make for it. The last is a guess where the shape is not known well, and the message says so. Pins of parts with through holes take 1.5 mm on the other side (vias in the pad under a chip are no pins, since 2026-12-28).
- A locked part stays where it is, whatever its wish.
- New boards are made large enough for the spots that are asked for.
- Check: `broken(board)` in `ecad drc` (`misplaced` in JSON, counts as errors), and `About::Wishes` in `ecad_finish::doubts`.
- Commands: `ecad fix FILE [PART WHERE...]` (`free` takes it back, without a part it lists all), `ecad heights FILE [front MM] [back MM]`.

## Modules on rows of pins (`arrange/src/plugged.rs`, 2026-12-30)
Rows that hold one plug-in module move as one part (`join_rows` in `problem.rs`, on top of `unit.rs`), and what lies under
it is kept free (`Shape::over`). Before, a board for an ESP32 got its two headers 26.2 mm apart and turned against each
other, with six plugs between them, and no mistake was found (issue 390).

- **Which rows**, the first that says it counts: the field `Rows apart` naming the other row; letters behind one name
  (`U1A` and `U1B`, `_L` and `_R`); the same name of a module as value; the pin order of an ESP32 at the nets. For J, P, CN and
  the like, letters alone are no proof. Not if other parts have such letters too: then it is a copied circuit. Two equal rows of
  7 pins or more, level and 10 to 60 mm apart on a finished board, stay together as well, but nothing is said about them.
- **How far apart**: the field, else the name if all modules of that name are alike (`KNOWN`, from KiCad's footprints), else how
  they stand if a module can fit there (a multiple of 1.27 mm, level), else a guess (`USUAL`). A guess is written into the field as
  such (`25.4 mm from U1A, a guess`) and is asked about, as ESP32 boards are sold with 22.86 and 25.4 mm. Files for the factory wait for that.
- **Which way round**: by the pins of an ESP32, else the first row on the left with pin 1 of both at the same end.
- **Under it**: no plugs, switches, batteries, LEDs, test points or parts with wires. Flat parts only if the board is full. Who
  gives a part a place there (`Placement`, or locked) is not contradicted.
- Check: `misfits` (rows, guess, under), with the line to measure. In `broken`, `ecad judge` ("Modules go in") and the window's list.
  In "Choose a layout" a guess is "One thing to measure" and no mistake.
- Fields: `Rows apart` = `25.4 mm from U1A` or `alone`. Command: `ecad fix FILE U1B 25.4 from U1A`.
- Checked: example `modules` on 468 boards of others finds 2 pairs by how they lie (the headers of a BeagleBone, and two equal plugs of vme-wren of which we don't know) and complains about none. Nine boards without modules come out
  the same as before to the byte. The board of the issue: 82 × 37 mm, nothing open, no errors in KiCad 11.
- Missing: rows on the two sides of a board, three rows and more on a new board, modules that stand on their edge, other pin orders than that of the ESP32.

## In the window (`crates/app/src/keep.rs`)
- The row "Place" of a part, on the board and in the schematic: wherever it fits, here, an edge, the middle, a side, or typed as above. Several parts at once too.
- Shift K or the pin in the panel keeps the selected parts where they are, and lets them go again. A pin stands at every part with a place of its own.
- "Here" is `Here::wish` in `arrange/src/here.rs`: `at X Y` with side and angle, but `left edge 12` for a socket whose footprint shows the board edge and that stands at it. So it stays at the edge on a smaller board.
- On the board an edge or a typed place is taken at once: this part is placed anew, the others stay. If there is no room, the panel says so.
- A hand counts more: a kept part that is moved or turned is kept at its new place, in the same undo step.
- What the board says is written into the schematic too, and undone with it (`Noted`). Not for a sheet that is used several times, as its parts are at another place each time.
- The same way (`tell_schematic`, `Said`) go the value, the name, "Fitted" and the footprint of a part if they are changed on the board. Otherwise the next update would take them back.
- Heights stand under the size of the board (O). The project file keeps them, so there is no undo.
- The list of mistakes has "Part is not where it is wanted" (put it there, or keep it here) and "Part is too tall". Until 2026-12-30 the first two buttons did nothing, as a click on such a mistake did not select the part.

## Tried (KiCad 11: no errors, nothing open)
- high-current-power, terminal at the top edge, LED `at 4 6`, coil on the back: 38 × 28 mm instead of 36 × 26 mm.
- StickHub, plug `left edge 12`, chip `middle turned 45`, a socket at the right edge, 3 mm on both sides: 42 × 30 mm instead of 38 × 28 mm. C38 (3.5 mm) and J1 (about 4.6 mm) can't keep to 3 mm on either side, and it says so.

## Next
- In the window: areas with a height of their own (`max 5 mm`) drawn by hand, and the heights of parts.
- Heights of a case that is no box, from its 3D model. (A case made in the CAD app hands its height over: `fit_case.rs`.)
