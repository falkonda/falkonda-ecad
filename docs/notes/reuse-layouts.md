# A finished layout used again with its circuit

State: 30 December 2026. What Altium does with rooms and KiCad with its multi-channel tool, without rooms: nobody draws,
names or sets up anything. Crate `ecad-repeat`; `ecad-blocks` keeps layouts, `ecad-arrange` moves them.

**Four ways it is used**
- `ecad repeat BOARD PART` and *Lay out 3 others like CH1* below a selected part (`crates/app/src/repeats.rs`): all circuits
  that are wired alike get the parts, tracks, vias, areas and printed things of this one. One undo step.
- The update from the schematic (`F8`, `ecad update`): a sheet whose parts are all new gets the layout of an equal
  sheet that is finished on the board, else the one that is kept with its page. `--no-layouts` switches it off.
- A block that is kept (`Shift B`, `ecad block ... keep`) takes its layout along, as `NAME.kicad_pcb` in the folder of the
  design block. A page `amp.kicad_sch` with `amp.kicad_pcb` beside it works the same way (`ecad_blocks::Layouts`).
- *Make a board* and *Place all parts* move each finished circuit as one piece and lay the rest around it.

**How equal circuits are found** (`wiring.rs`, `circuits.rs`, `equal.rs`)
- Sheets that are used several times, by the ids in the path of each part. Then parts that are wired the same way, which
  begins at equal parts and follows the nets in all copies at once. `copies` finds the others for any set of parts.
- `Circuit::parts` names the parts of each copy in the order of the finished one. `None` is one that this copy lacks.

**What belongs to a layout** (`take.rs`): copper of nets that lead nowhere else, and of the others only what lies between its
parts. A track that goes on to other parts is cut at the border (`Copper::cut`).

**Where copies go** (`room.rs`), in this order:
1. Where it stands, if most of its parts (by pads) lie like those of the finished one, or its main part is locked.
2. Going on in a row or column of copies that are there already, at the same distance, gaps first (`go_on`).
3. A new row or column beside the finished one, 4. any free place near it, 5. beside the board.
- Where it stands also means up to 10 mm beside that, or up to 2 mm if it is finished in its own way; else that one stays
  as it is. With 10 mm for all, 525 more connections were open on the 255 boards below, now 16.
- It is tried on a coarse map of bits first (`bits.rs`) and then with true distances (`exact.rs`), also to words and
  drawings made of copper.
- Old tracks of a copy go only if they are its own or in the way. What cannot be laid is named, never forced. That
  includes tracks whose net has a wider gap in the copy than in the finished circuit (`Own::too_tight`).

**Finished circuits as pieces** (`crates/repeat/src/whole.rs`, `crates/arrange/src/whole.rs`)
- `wholes` finds them by itself: beside the outline (or no outline is drawn), not locked, at most a quarter of the inner
  connections open. So whoever puts finished circuits beside a board needs to tell nobody.
- The search sees a board without their copper and one large part (`lead`) for each. `Proposal::apply` moves the copper.
- Equal ones are put in a row like other equal circuits. They are turned, but not flipped.
- `Options::splits` takes them apart. *Make a board* tries that as well if connections stay open, takes the better one and says so.
- If a kept layout has tracks on inner layers, the new board gets that many layers.

**Numbers** (4 cores)
- 255 boards of KiCad's demos and tests (`--example trial`), 98 of them with equal circuits, 160 groups. As they are: new
  faults on one board, `ultrasound`, which has 55 shorts to begin with. With `--bare`, where the copies lose their tracks
  and lie beside the board: 537 of 551 copies laid out again; new faults on three broken boards and on `issue11814`,
  where a rule allows smaller gaps in one area only.
- KiCad's mixer without tracks in three of its four channels: all three back in 0.3 s, 30 connections open against 148.
  The real KiCad 11 finds the same 12 errors as on the finished demo, 3 in each channel.
- A kept amplifier (29 parts) twice in a new project, `ecad make`: about 30 s, both like the kept one, nothing open.
- Three of them, a 3.3 V supply and a USB input: everything connected, on 11,016 mm². Placed anew without the kept
  layout the same parts need 5,208 mm², as KiCad's amplifier is laid out loosely. `--no-layouts` gives that board.
- The button is worked out in the background: 0.7 s on a board with 2,079 parts and 124,541 tracks, 15 ms on the mixer.

**Traps**
- Rules of a `.kicad_dru` that hold only somewhere are not looked at when a copy goes elsewhere. The design check finds it.
- Ids of nets differ between boards: always go by the name, and by the place of the pad for equal numbers.
- Whoever changes how circuits are found changes where the arranger puts them (`alike.rs` uses it).
- An update of a board whose copies are partly moved by hand leaves them alone. Only the button and `ecad repeat` change them.

**Not done:** a layout for a part of a kept circuit, a new copy put on the other side of the board by itself (one that
lies there already is laid out there), a room that keeps its copies alike while
one of them is changed (today: click again).

Checked by `crates/repeat/tests`, `crates/arrange/tests/wholes.rs`, `crates/finish/tests/kept.rs`, `crates/app/tests/app/repeats.rs`.
