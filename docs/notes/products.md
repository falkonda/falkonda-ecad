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

## Numbers that are not proven
`family.rs`: housings, contacts and wire ranges of JST PH, XH, SH, ZH, VH and Molex PicoBlade were read in the makers'
catalogues (2026-12-30), and 2 A for PH. The other amperes, all of GH, Micro-Fit, Mini-Fit and the board-to-board plugs are from
common knowledge and only find what is clearly too thin.

## How it is checked
`crates/product/tests/boards.rs` has one mistake each and some boards with none. The command and the window have a test
from two boards to the files. `cargo run -p ecad-product --example plugs PROJECT...` shows what plugs are taken for.
Tried with KiCad's demos: the four-pin I2C plugs of RoyalBlue54L and CM5 Minima have another order, which is found.
No public product with several finished KiCad boards was at hand, so false alarms on real pairs are not counted yet.

## Next
All boards in 3D with what collides, a new board from a plug of another one, a drawing of each cable, bundles that branch,
the simulation of all boards at once.
