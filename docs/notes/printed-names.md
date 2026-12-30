# Names and marks printed on the board
Why: a board can pass ERC and DRC and still be soldered wrong, because C1 is printed beside C5. KiCad and Altium do not check this.

## State (2026-12-28)
- `ecad_advice::names(board, roles)` (`crates/advice/src/names.rs`) gives tips, most with a fix. Used by `ecad names BOARD [--fix] [-o FILE]`, `ecad drc` (a wrong name or mark counts as an error for the exit code; JSON key `printed`), `ecad make`, and the window's tips for a board (`places`).

| Kind | Level | What | Fix |
| --- | --- | --- | --- |
| `wrong-name` | error | Text of a footprint, or loose text, that reads like a reference but is that of another part | Prints the true one, or takes it away |
| `same-name` | error | Two parts with one name | none, it is the schematic's |
| `mark-at-wrong-pin` | error | `+`, `-`, `K`, `A`, the bar of a diode or the dot of a chip at the other end | none, look at the datasheet |
| `word-at-wrong-pin` | error for + and -, else tip | A loose text that is read for another pin than it means: `+` at a ground test point, `5V` at one with 3.3 V | Moves it to its pin, or takes it away |
| `half-marked` | tip | A connector with a plus and no minus, or the other way round (`signs::half_marked`) | Prints the missing sign |
| `no-words` | tip | Connectors, buttons and LEDs at which nothing is printed | Prints + and -, BAT, GND, TX, RESET and so on |
| `name-beside-other` | tip | A name nearer to another part with the same letters than to its own | Moves it with `ecad_arrange`'s names |
| `name-unseen` | tip | A name under another part, or over 4 mm from its own and beside another one | Moves it, if there is a better place |
| `no-name` | tip | Parts without a printed name, on boards where most have one | Prints those that have room |

- `name-unseen` on 40 boards of professionals and KiCad: 17 have such names, of the mixer R10 is 53 mm from its part, of the tinytapeout board J18 25 mm. A module that lies over the part itself does not count.
- Few false alarms count more than every odd case. So left out: names beside parts with other letters, plus signs drawn as two lines, dots of packages whose pin 1 is in the middle of a side.
- How near counts as misleading is in `crates/arrange/src/labels.rs` (`seems_of`). The placement uses the same measure as a cost (`MISTAKEN`), so our own boards rarely have it.

## Words at connectors, buttons, test points and LEDs (`crates/arrange/src/signs.rs`)
- `signs` finds the words: names of nets (without what the pins of a part have in common), behind a fuse, diode or resistor if the net has no name, the pin of the chip there, and the value of the part ("SOLAR 5V 1W" gives "SOLAR 5V"). Order numbers and names of symbols say nothing, and then nothing is printed.
- A page used several times gives all its sockets one value: "CH1" on four of them. The name of the page in use says which one it is (`tell_apart`); without one, nothing is printed.
- Which pin is plus goes by the pin, not by the net whose name was read: behind a fuse that is another net, and such plugs got a minus at both pins from pull request 311 to 340. The check now calls a sign at the wrong pin of a plug an error, also where the net has no name.
- Two pins get + and - only if one is a ground or a minus by name and the other one a supply, or the part a battery or another source.
- `signs/place.rs` puts them in one line beside the part, each at its pin; one by one if there is no room for a line. Names of parts make way, but not for words at LEDs and test points. `problem.rs` keeps 0.8 mm beside the courtyard free for them (`signs::rows`, `signs::room`).
- `ecad_finish::complete` prints them on new boards. Where somebody printed such words, the rest stays blank and only the tip `no-words` offers them.
- Names stay within 3 mm past the end of a part (`PAST` in `labels.rs`); on large ones a quarter of the side was 17 mm away, on the pins of others. In the middle of a large part is better than far away (`ON_LARGE`).
- `signs/check.rs` finds words at the wrong pin. A plus is right at every pin of the net that it belongs to, also at a test point of the battery beside the plug: the check called that wrong once, and its repair would have moved the plus to a solar plug. A new layout with a plus or minus at a wrong pin counts like five lost names. Stitching vias count as test points in `ecad_roles`, but nobody measures there.
- Plus and minus stay within 4 mm of their pin and off other parts, which would cover them (`is_lost`), and never stand upright, as a minus reads as a one then. Without a place they are left out, and a new layout pays for that. Names keep off them on all sides.
- A plug with 3 to 6 pins whose words have no room counts as one lost word, also if its title is printed.
- When parts move, a label that people could take for another pin at every free place is left out, and `left_out` in `ecad-finish` says so. A wrong + is worse than none.

- A word is read for a pin at its pad and straight out from there to the edge of the body, if no other pin is in between (`pin_rooms` in `loose.rs`). Measured from the pad alone, a button behind a terminal was nearer to the free place outside, so 5V, SIG and GND went under the terminal, where nobody sees them once it is soldered. Pads count only on the side where they have copper: a card socket on the back made a warning about a test point on the front. Words that the own part hides (`Printed.covered`) count as lost when layouts are compared. On 7 finished boards none is hidden, and 37 boards of people have the same warnings as before, but for that false one.
- A word for a whole part goes no farther than 1.2 mm from it if any other part is nearer (`ASTRAY`): "5V" of a plug stood beside a resistor. Where plus and minus are printed already it never stands nearer to another part, and a number never nearer to the minus, which reads as -5V (`AtPins`). 811 of 815 words on 38 boards keep a place.
- A module on pins that lies over a lamp is near everywhere, so it does not count when a word is given to the nearest part (`is_strayed`).
- A word for a whole part, such as BOOT, has to be twice as near to its own part as to any other that people touch (`CLEARLY` in `signs/place.rs`). It was printed between two buttons before.
- The word of a lamp makes names go somewhere else, but is left out sooner than that a name has no place. New boards keep 1.5 mm along each lamp and button free for it (`signs::lamps`).

## Which names are printed (`crates/arrange/src/names.rs`)
- Finished boards print the names of all small parts of a side or of none (example `named`, 37 boards of professionals). So there is no choice part by part: `Need` sorts parts into those that people touch (plugs, switches, test points, batteries), other parts, small ones (R, C, L, FB, RN up to 8 mm², a 1206) and those that nobody looks for (holes, fiducials, logos, single pads).
- `print_names` places all names on a copy and looks how many of the small parts found no good place (`how_bad`). Over a quarter (`CROWDED`), all small parts of that side go without. If one side is crowded, the other one follows from an eighth on.
- On a board with parts of a person, new small parts follow the others of their side (`habit`), and a name that was hidden before stays hidden. `complete` in `ecad-finish` does this for new boards and new parts.
- What a person says: for the board the text variable `PRINTED_NAMES` of the project (`all`, `larger`, `none`; not there means automatic), for a part the field `Print name` (`always`, `never`), on the board and in the schematic. An update from the schematic obeys the field (`obey`). A name that somebody asked for is printed even where nothing is free, and the window says so.
- A name whose only free place is under another part, or far away beside parts of its kind (`LOST`), is left out and reported, unless somebody asked for it or had it printed before. The diodes of StickHub had theirs under the chip.
- Names keep off vias (`vias`), as the letters break up at the holes. Words at connectors look for a place off the vias first and then for any (`off_vias` in `signs/place.rs`): one with a hole in it is better than none. On 37 boards 679 of 1,024 words have a place, before 703 of 1,043: 19 were printed twice, and on Jetson 14 at lamps and test points make way for names, which keep off the vias.
- Names keep off lines and text that are drawn on the board itself, not only off those of parts (frames around a circuit).
- A part that prints its own value (`USB5` in the silkscreen of its footprint) does not get the same word again from `signs`.
- Names that are fine stay where they are (`homeless`). Hidden names stay in the file, and the drawing for assembly (`ecad drawing`) shows them all.
- The tip `no-name` leaves out parts whose name is missing on purpose.
- The name of the board and its revision are printed on new boards (`title.rs`), as `${TITLE}  Rev ${REVISION}`, so a later revision does not carry an old number. A new board takes the title block of its schematic (`ecad_finish::titled`).

## Names of parts (`crates/arrange/src/labels.rs`)
- All names are placed together: each has up to 160 places (`choices`), and a search (`choose`) finds the best set, first with chance and then without. One after the other, the last ones ended up far away. 920 names on 15 boards of professionals, placed again: farther than 2 mm 29 before and 15 now, than 4 mm 17 and 6, nearer to another part with the same letters 44 and 12. The people who made them: 16, 0 and 30. It takes 0.1 s for a board. A name that finds nothing among its 160 best places looks at all of them, and up to two others move for it (`rescue`). While words are printed that is the last resort, after words that only help are left out: as an earlier step it put 8 of 275 names farther than 2 mm away instead of 3.
- When a new board is made smaller, each name that is hidden, far from its part or under another part, where the body covers it once the board is built, counts like 2 % more area (`astray`, and `NAMES` in `trial.rs`). Five new boards from their schematics, 275 names: under another part 25 before and 3 now, farther than 4 mm 9 and 5, nearer to another part with the same letters 20 and 16. A part that itself lies under a module on pins has its name there too (`lies_in`). So does a part without any word, and a missing plus or minus twice: the words are printed on a copy of each finished layout to see that (`printed` in `trial.rs`, `Printed.lost`).
- On small boards 2 % is less than one row of a millimetre, so names always lost against size there: a name counts like at least 16 mm2 (`NAME` in `trial.rs`). The board of the course "A lamp that blinks", 8 starts: 231 instead of 226 mm2, names farther than 1.5 mm 0.75 instead of 1.25 a board, lost words none instead of 0.38.
- A name nearer to a part with other letters costs a little too (`CARELESS`, 0.4). 5,567 names on 42 boards of professionals, placed again: 602 of them are nearer to any other part, 793 before and 988 as people left them; under another part 23 and 44; farther than 4 mm 33 and 26. With 0.8 and 1.5 hardly fewer.
- The rooms of the pins and the members of groups are worked out once per part and once per file (`PinRooms`, `ecad_edit::Members`). On the largest demo board (Jetson) the names are checked in 1.8 s, 5.3 s before.

## How to check
- `cargo run --release -p ecad-arrange --example print_names -- [auto|all|larger|none] [--write FOLDER] BOARDS` chooses the names anew and compares that with what people printed.
- With `kicad-cli pcb drc` before and after `print_names -- auto --write` on 34 boards: 1,198 warnings about the silkscreen became 1,092, though more names are printed. Only one board got a new one: RoyalBlue54L, whose text is in a font that KiCad draws wider.
- `cargo run --release -p ecad-arrange --example name_places -- BOARDS` measures how far names are from their parts (`KEEP=1` as they are, `TELL=1` lists the bad ones, `ANY=1` counts parts with other letters too).
- `cargo run --release -p ecad-arrange --example signs -- [--print FOLDER] BOARDS` lists the words and compares them with what people printed. On 104 boards 2,099 words, 1,280 of them have room (most of the others are test points and LEDs on full boards), and no plus or minus without a place.
- `cargo run --release -p ecad-advice --example names -- [--fix] BOARDS`. On 81 finished boards: 3 marks at the wrong end, all in KiCad's demos and true (sonde xilinx D1 and D2, video D6), 15 boards with names beside others, 17 with missing names, 3 with names twice, no wrong name. No word at a wrong pin on 104 boards.
- After `--fix` 4 boards still have one or two strayed names, where there is no room.
- Never seen on a real board so far: `wrong-name`. Only the unit tests have it.
