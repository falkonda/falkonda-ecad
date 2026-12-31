# Several boards in one product

Crate `ecad-product`, command `ecad product`, page `crates/app/src/product.rs` (`Command::Product`).

## How it works
- `NAME.ecad_product` is JSON (`file.rs`): boards by relative path, links by `Board.J3`, a cable or none, own pins, and what
  was said to be fine (`Finding::key`). Unknown keys stay. Boards are never changed.
- `Member` is what counts of a board. The schematic decides the nets, as it is ahead while one works; the board gives the
  places of the pads, what a part is, and the amperes. Either alone is enough.
- **Nets that end on their own board count here**: `Roles` drops them, so `Member` takes nets from the pads themselves.
- `meet.rs`: which pins touch is decided by where the pads are, seen in a mirror, not by numbers. KiCad draws a socket with pin 2
  on the other side of pin 1 than a header, so header and socket fit, and two headers swap their rows. Parts with pins
  through the board may also be meant for its other side (`Fit::Behind`): only a note.
- `whole.rs` makes one net of all that is joined. `judge.rs` looks at the wires, then at these nets, grounds and cables.
- Findings say only what the files show. TX on TX counts as wrong only if pins that send meet; bare names alone are a doubt.
  `GPS_TX` on `GPS_TX` is right. SDI and SDO are left out, as they are named from either side.
- `wires::by_name` crosses the wires of a cable by names; it is the repair of most findings at cables.
- `suggest.rs`: sure only with four pins that agree, a signal among them, and no other plug near as good. The window joins
  sure pairs when a board was added, never when a file is opened.
- `suggest.rs` also tries a cable that crosses its wires, by names, where straight ones don't meet their like. Such a pair is only
  offered, never joined without a question.

## In 3D
Crate `ecad-together`, page `crates/app/src/in_case.rs`, words `together`, `step`, `gap` and `put` of the command.
- `Body` is a board with the shapes of its parts. **Making one waits for the shared threads, so never call it on one of them.**
- `plug.rs`: a plug opens at `Mouth`: where, which way, its pins in its own plane, how deep. `stand.rs` lays the pins of one onto the
  mirrored pins of the other, face to face. The distance is header base plus socket, or the taller of the two for small plugs that
  vanish in each other. `Link::gap_mm` says it exactly, and `Joint::is_guess` tells that a plug had no model.
- Boards in each other are a group and move as one. `Used::spot` holds one board, and its group comes along. All others are laid beside
  what they have a cable to. When the window moves one, it writes a spot for every group, or the others would be laid anew.
- `clash.rs` compares triangles of parts of different boards, not of plugs that sit in each other. The findings `beside`, `height` and
  `clash` join those of `judge` on the page.
- `ecad_render3d::Renderer` has members, each with its own board, parts and place. Its calls for one board are for member 0. The last
  one holds the cables. `set_loose`, `set_place` and the like begin the picture anew: call them only when something has changed.
- The picture lies under the interface as `Frame::inset`.

## A new board from a plug
Crate `ecad-mate`, word `begin`, and `new_board` on the page.
- `plug.rs` finds the counterpart in the libraries, those of the other project too. `page.rs` draws the schematic, `board.rs` lays the
  plugs. Everything is worked out before the first file is written.
- **Both boards have the same coordinates**, as if one looked through them from above, so plugs lie pad on pad and edge and holes are copied.
- All plugs look at one side of the other board, the one with most pins. A single row of pins that is drawn on the other side fits
  all the same, and is only told (`soldered-behind` in `stand.rs`). Real boards do that: RoyalBlue54L has J1 on the back and J2 on the front.
- Where the plugs lie nearer to the edge than a new project allows, the new one gets that smaller gap in its rules.
- Supplies have global names and one sign with a power flag each, so the electrical check has no errors. That each other net has one pin only
  is still said, until something is joined to it.

## Numbers that are not proven
`family.rs`: housings, contacts and wire ranges of JST PH, XH, SH, ZH, VH and Molex PicoBlade were read in the makers'
catalogues (2026-12-30), and 2 A for PH. The other amperes, all of GH, Micro-Fit, Mini-Fit and the board-to-board plugs are from
common knowledge and only find what is clearly too thin.

## How it is checked
`crates/product/tests/boards.rs` has one mistake each and some boards with none. The command and the window have a test
from two boards to the files, and to 3D.
`crates/mate/tests/begin.rs` begins boards at headers and at a cable, and nothing may be wrong between the two. A new board for J1 and J2 of
RoyalBlue54L has no error in either check.
`crates/together/tests/boards.rs` has headers, sockets and parts at known places; `cargo run --release -p ecad-render3d --example
together3d` draws a product without the window. `cargo run -p ecad-product --example plugs PROJECT...` shows what plugs are taken for.
Tried with KiCad's demos: the four-pin I2C plugs of RoyalBlue54L and CM5 Minima have another order, which is found.
No public product with several finished KiCad boards was at hand, so false alarms on real pairs are not counted yet.

## Next
The case itself from a STEP file in the same picture, a drawing of each cable, bundles that branch,
the simulation of all boards at once.
