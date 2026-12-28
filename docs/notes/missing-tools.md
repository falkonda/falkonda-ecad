# What other board programs have and Falkonda does not

Compared on 2026-12-28 with what Altium Designer, Cadence Allegro X, Siemens Xpedition and KiCad 10 (and what is
announced for 11) say about themselves in public. "Missing" means that a search through our code, commands and
guides found nothing; look again before you start one. For Xpedition the public page names few tools, so that part is thin.

Worked off from the top. One is finished, with window, command, guide and tests, before the next begins.

## Ranked by how much it helps

| | Tool | Who has it | State here |
| --- | --- | --- | --- |
| 1 | Blind, buried and laser vias as a choice, with what they gain and cost | all | Laid by hand and checked, with a choice where they may be; the autorouter doesn't use them yet. See [short-vias](short-vias.md) |
| 2 | The finished board as a STEP file for the case | all | Parts are read from STEP, nothing is written |
| 3 | Drawings for factory and assembly: sizes, layer stack, drill table, where each part goes | Altium (Draftsman), Allegro, KiCad in part | Drill map and prints in true size; dimensions are read and shown, not drawn |
| 4 | IPC-2581 | all | Missing |
| 5 | ODB++ | all | Missing |
| 6 | Check against one factory's limits, before the order | Allegro (DesignTrue), Xpedition (Valor) | Rules by hand only |
| 7 | Panels: several boards on one sheet, V-cuts, tabs, fiducials | Altium, Allegro, Xpedition | Missing |
| 8 | Compare two versions, and merge them | Altium, KiCad 11 | Earlier versions can be brought back, not compared |
| 9 | Line up and spread parts evenly; find and replace; change many things at once | all | Missing |
| 10 | Swap pins, gates and pairs, and tell the schematic | all | Missing |
| 11 | Layout used again together with its circuit | all | Equal circuits are laid out alike by themselves; blocks keep no layout |
| 12 | Places for test probes: chosen, and how much they reach | Altium, Allegro | Test points are written out, not planned |
| 13 | Rows of vias along a line or edge; copper spread evenly over a layer | Altium, Allegro | Ground vias come with the router only |
| 14 | Holes drilled back, set in the window | Altium, Allegro, Xpedition | Read, checked and written; can't be set |
| 15 | Rigid-flex: zones with their own layers, bends, bending radius | Altium, Allegro, Xpedition | Missing |
| 16 | Several boards in one product, and the cables between | Altium, Xpedition | Missing |
| 17 | Remarks at a place, and a review with a list to tick | Altium 365, Allegro | Missing |
| 18 | The board as a 3D PDF | Altium, KiCad | Missing |
| 19 | Several people on one board at once | Altium, Allegro (Symphony), Xpedition | Missing. Needs a server, which people would run themselves: only a plan for now |
| 20 | Parts inside the board, bare chips with bond wires, circuits on bodies | Altium, Allegro | Missing. Few need it |

Being built elsewhere: a page for the rules and net classes.

## Areas with work of their own
Each is worked on by itself; take away here what is done.
- **Simulation:** tolerances and worst case, parts used beyond their limits, expected lifetime (Allegro has both).
- **Part library:** prices and stock while one draws, replacement parts, one library for a team, editors for symbols and footprints.
- **Routing by hand:** whole buses when a big chip moves, tracks that follow a rough sketch, curved tracks everywhere, zigzag against the weave of the glass.
- **Fast signals:** how one line of a pair lags along its way, dielectrics that change with frequency in the stack.

## What no other program has
Not proven: none of the four mentions them where we looked.

| | Idea | Why |
| --- | --- | --- |
| A | **First switch-on, step by step.** When the real board arrives: measure here, it should say 3.3 V. If it doesn't, the likely cause and the next place to measure | The simulation knows each voltage already. Today this is a day with a meter and the schematic |
| B | **Pins chosen by the board.** The free pins of a processor are given out so that the tracks get short, and the program gets a file with the new pins | Everybody does this by hand, over and over. We have board, chip and program in one place |
| C | **What makes this board dear.** Each reason in one list, with the change that removes it: "four vias of 0.2 mm; at 0.3 mm they cost nothing" | Prices are only seen at the end, when changes hurt |
| D | **Broken on purpose.** Each part open, shorted or turned round once, in simulation: what dies, and would the test find it? | Safety reviews ask for this list, and people write it by hand |
| E | **Two versions compared by what they do.** Not only which track moved, but "the regulator is 8 degrees cooler and starts 2 ms later" | A list of moved tracks doesn't say if it got better |
| F | **Heat and buttons in the real case.** Air, screws, plugs and fingers checked with the case around the board | Board and case are in one program only here |
| G | **Will it solder?** Small parts that would stand up, because one pad cools slower than the other | It shows up only in the factory, and we know the copper around each pad |

## Sources
[Altium features](https://www.altium.com/altium-designer/features),
[Altium documentation](https://www.altium.com/documentation/altium-designer),
[Allegro X data sheet](https://cadmicro.com/wp-content/uploads/allegro-x-datasheet.pdf),
[Xpedition](https://www.siemens.com/en-us/products/pcb/xpedition/enterprise/),
[KiCad 10](https://www.kicad.org/blog/2026/03/Version-10.0.0-Released/),
[KiCad after 10](https://forum.kicad.info/t/post-v10-new-features-and-development-news).
Of those, some rows (panels, back drilling and test points of Altium and Allegro, Xpedition's Valor and rigid-flex) come from
general knowledge and not from these pages.
