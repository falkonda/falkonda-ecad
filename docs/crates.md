# The crates

Falkonda is a workspace of small crates, all named `ecad-*` and all in Rust. Each part of the engine
stands alone, so the window and the `ecad` command use the same code. How they fit together is in
[port-architecture](notes/port-architecture.md).

| Crate | What it does |
| --- | --- |
| `sexpr` | Reads and writes KiCad files without losing anything |
| `geom` | Points, arcs and outlines in whole nanometres |
| `board` | The board data model |
| `edit` | Undo and other things that all editors share |
| `schematic` | Schematic pages and their editing, the sheet hierarchy, and nets under KiCad's names |
| `rules` | Net classes and design rules, and what they mean for actual items |
| `text` | KiCad's stroke font |
| `scene`, `render` | Turns boards and schematic pages into shapes and draws them, on the graphics card or on the processor |
| `app` | The desktop window: look around boards and schematics, search them, change and save them, lay tracks, and go from one to the other |
| `poly` | Joins, cuts and grows polygons, with the same points as KiCad |
| `shape` | The outlines of everything on a board, the distances between them, the board's edge and courtyards |
| `compute` | How much of the computer heavy work may use |
| `connect` | What touches what, the nets that copper takes from pads and zones, and connections that are still missing |
| `fill` | Pours the copper of zones, with the same points as KiCad |
| `teardrop` | Copper that widens the ends of tracks towards pads, vias and wider tracks, in the same places and shapes as KiCad |
| `drc` | Finds what breaks the design rules of a board, with KiCad's words and numbers |
| `isolation` | Finds what carries the mains and which parts isolate, how far apart that has to be by IEC 60664-1, keeps new boards to it, and says where a board has less |
| `route` | Lays and drags tracks, vias and differential pairs that go around others or push them aside, like KiCad's router; moved parts take their tracks along, and all pads of a chip are led out at once |
| `tune` | Makes tracks of a whole board as long as its rules and its fast pairs need, with calm shapes where there is room |
| `autoroute` | Routes whole boards by itself: plans all nets at once, settles their fights, pulls the tracks tight, and says what could not be connected and where |
| `roles` | What the parts and nets of a board are for, and which parts belong together |
| `congest` | A quick estimate of how well the parts can be connected where they stand, for placement |
| `arrange` | Finds good places for the parts: searches many layouts at once and gives the best few, with a reason for each part. New boards get an outline, connectors at its edge and holes in its corners. Circuits that repeat are laid out alike, also without a repeated sheet, radio parts go under their metal shield, and knobs and connectors stand in rows. The names of the parts go where they can be read. Can route the best few to see which one really is the best |
| `repeat` | Finds circuits that are on a board several times, by their sheets or their wiring, and lays them out like the finished one: parts, tracks, vias, areas and names |
| `outline` | The shape of a board: rectangle, round corners, circle, ring or L with typed sizes, found again on any board, or an outline with holes from a DXF drawing of the case |
| `mend` | Repairs mistakes on a board: works each repair out on a copy, checks everything again, and only offers what works. In the list of mistakes and as `ecad repair` |
| `renew` | Finds, fetches and checks new versions of the program, puts them in place, and goes back to the one before |
| `earlier` | Keeps what a board or schematic was before it is saved over, and goes back to it: in the window and as `ecad earlier` |
| `diff` | What is different between two boards or schematics, in words, also against a commit of git |
| `merge` | Puts what two people changed in the same file into one, by parts and tracks, and says where they disagree |
| `guide` | What a design still needs and why: open points as tips, short [lessons](../crates/guide/lessons/en), and courses that build a real board |
| `fab` | Files for making the board: Gerbers, drill files and part positions |
| `solid` | Reads the 3D models of parts, STEP and VRML, as triangles with colours |
| `script` | Scripts that read and change boards and schematics, in [PartScript](https://github.com/falkonda/PartScript). The guides for [boards](../crates/script/GUIDE.md) and [schematics](../crates/script/SHEET_GUIDE.md) are also for language models. In the app, F9 opens a panel to write and run them |
| `casing` | True bodies of parts, drawn from the dimensions in their data sheets |
| `datasheet` | Reads pins and package sizes out of data sheets (PDF), each in two ways, and makes the part |
| `flex` | Boards that bend: flexible parts, bends and stiffeners, what would break, and how the board is folded |
| `space` | The board as a body in space, folded if it bends, where the models of its parts stand, and what is in the way |
| `step` | Writes the board with its parts as a STEP file |
| `drawing` | Drawings of a board for the board house and for assembly, as a PDF |
| `exchange` | The whole board in one file for a factory: IPC-2581 and ODB++ |
| `even` | Lines parts up and spreads them evenly. The router takes their tracks along |
| `table` | The parts of a schematic as a table, to change many at once, and as CSV |
| `replace` | Finds words in a schematic and on a board, puts others there, and tells which nets that would join |
| `pins` | Chooses the pins of a processor so that its tracks get short, changes the schematic, and writes the pins for the program |
| `panel` | Several copies of a board on one sheet: grooves or bridges, strips, marks and holes for the machine |
| `product` | Several boards as one product: plugs, cables, and what is wrong between the boards |
| `mate` | A new board from the plugs of another one: the plugs that fit, with the same nets, where they meet |
| `together` | Boards of one product in space: where each stands, what is in the way, and the cables |
| `render3d` | Draws the board in 3D on the graphics card, with shadows; says what the pointer meets |
| `blocks` | Turns parts of a schematic into a block with pins, uses blocks again, and keeps them for other projects in KiCad's own form, with their finished layout. Has ready blocks with calculated values: a USB-C input and supplies |
| `library` | All symbols and footprints of the KiCad libraries in one small file inside the program, a search that understands order numbers and typing mistakes, and the libraries of a project |
| `package` | Footprints from the dimensions of a package and symbols from a pasted table of pins, as datasheets give them |
| `parts` | The parts of the user: takes over downloaded zips and KiCad files, new and old, and keeps symbol, footprint and 3D model together |
| `shops` | What a design needs, who has it and for how much: reads the lists of shops (CSV and Excel), asks Farnell and TME with the user's own free key, knows what is at home, and writes a list to order by |
| `draft` | Changes symbols and footprints by hand: pins, pads, shapes and texts, with undo, and says what would not work. What it doesn't understand in a file stays as it is |
| `collection` | Parts that many people add to, as in falkonda/parts: checks them for mistakes, shows their pins as a table, makes the pack that Falkonda reads, and gets an own part ready for it |
| `instead` | Parts that can stand in for another one: same pins, package and function, with what is worse about them |
| `spice` | SPICE netlists and model libraries, read as ngspice reads them |
| `simulate` | the circuit of a schematic with the models of its parts: as a SPICE netlist, or simulated, with signals such as `P(U1)` and measurements |
| `bench` | Powers up a whole board in simulation, without setup: voltages, currents, losses and warmth, and what gets lost in the copper. Parts get models by their values and names, and it tells which are guesses and what is left out. Then it plugs the board in: how high the supply jumps, in which order all come up, and how far they fall when all chips take their most at once. For each chip it knows the impedance of its supply over frequency, what it should be, why it is too high and which capacitor repairs that. In the app, F10 draws the warmth on the board and each supply over time. It can also run on and on while buttons are pressed, knobs turned and pins switched, with lights, logic chips, timers, amplifiers, relays, drivers of motors and lines, motors, steppers, fans and servos that turn, optocouplers and analog sensors at work, and with an ATmega328P, STM32F103 or ESP32-C6 that runs its real program, in Python too on the last one, and speaks to the displays and sensors: in the app with F11, where LEDs glow on the board, its buttons and knobs are used where they are, and a click on a track shows its voltage over time |
| `copper` | How currents spread over the real copper of a net, through tracks, vias and areas, and what they lose; how large a coil it is over its ground, and how areas ring |
| `heat` | How warm each place of a board and each part gets, with all copper layers, vias and the air around it, and a picture of it |
| `sim` | Circuit simulation: the state at rest, sweeps, small signals and behaviour over time |
| `chips` | What chips around a processor do, from their data sheets: displays (dots, letters and colour), lamps with a chip, sensors, memories, clocks, converters, meters, port expanders |
| `air` | What a simulated board reaches by Wi-Fi: a router that every program finds, addresses, names, time, a way out if it is allowed, a phone that joins the network of a board |
| `player` | Plays the sound of a running board through the computer |
| `mcu` | Processors that run their real program cycle by cycle: the ATmega328P and its smaller relatives, the STM32F103, and the ESP32-C6 |
| `advice` | Tips about signals, power and noise, for a board and for a track that is being drawn, the right widths, and why each part, track and via is as it is |
| `intent` | What each net carries, and what that asks of its tracks: impedance, speed, current |
| `stackup` | Which copper layers a board needs, why, what each is for, and how makers build them |
| `classes` | Finds the fast signals of a board, works out width and gap of their tracks on each layer and which are equally long, and writes net classes, tuning profiles and rules |
| `signal` | Impedance, delay, crosstalk, current and voltage drop of copper, with a field solver |
| `wave` | Lines, holes and parts as a network at each frequency: scattering (Touchstone files too), loss, crosstalk between lines, and the eye at the end |
| `fields` | Electromagnetic fields in space, followed through time, for antennas |
| `antenna` | Antennas made of the copper of a board, and what a network analyzer would see of them |
| `vna` | A network analyzer for boards that are not built yet, and the small parts that match an antenna or tune an NFC coil. In the app with F12: click an antenna or two pads |
| `noise` | What a board sends out by accident: which signal or regulator, by which cable, and how that stands to the FCC and CE limits. An estimate, never a pass |
| `channel` | Fast signals of a finished board as such networks: what each receiver sees, whether that is enough, why, and what would make it better |
| `import` | What designs of other programs become: one model, one writer and a report of what differs, for all formats |
| `altium` | Reads designs of Altium Designer: boards, schematics and whole projects |
| `eagle` | Reads designs and libraries of Eagle, today's XML and the old binary files |
| `easyeda` | Reads designs and libraries of EasyEDA, Standard and Pro |
| `cadence` | Reads boards and footprints of Allegro and OrCAD's board program, from version 16 on, and schematics and symbols of OrCAD Capture |
| `pads` | Reads boards of PADS from its text files |
| `formats` | Knows the files of other programs and turns them into projects |
| `migrate` | Brings over whole folders of other programs: every design becomes a project, every library one of the user's own |
| `link` | Lets an AI program on this computer work on the design that is open in a window: the protocol (MCP), the bridge that `ecad serve` is, and the door that a person opens. Knows nothing about boards |
| `cli` | The `ecad` command |
| `compare` | Compares our drawings, nets, design rules, connections, copper, teardrops and what the design check finds with those of the real KiCad |
