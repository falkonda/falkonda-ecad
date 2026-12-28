# Line up, spread evenly, select alike, find and replace

State: 28 December 2026.

**Lining up** (`crates/even`, `crates/app/src/even.rs`, `ecad line-up`)
- `offsets` only knows boxes. `face` is what the eye lines up (pads and body), `room` is what nothing else may lie in
  (courtyard). In a schematic the face is made of the pins, which are on the grid, so wires get straight.
- Nothing ends in a pile. Things on one line are pushed apart the other way, around where they were. Spreading without
  enough room puts them side by side.
- Locked parts give the line. Without them a middle line goes where most things are already.
- Each part goes on its own, those first whose new place is free. The router carries its tracks (`move_all`). It is one
  change to undo. `bumps` names parts that lie on another one only since then. The window does it and says so; the
  command refuses without `--anyway`.
- Trap: a board seen from the back has left and right the other way round.

**Find and replace** (`crates/replace`, `crates/app/src/replace.rs`, `ecad replace`)
- Labels, supplies and pins of sheets count as names of nets and change together, or a net would be cut.
- A new name that is there already within its reach (one page for a label, everywhere for a global one or a supply)
  is `Joins`, a name of another part is `Taken`. Both are left out unless somebody ticks them.
- Names on the board come from the schematic. Only texts of the board itself are changed there, unless it has no
  schematic.
- Net classes go by names in the project file, which is not changed. `lost_rules` tells which ones fit nothing any more.
- Not done: values that differ only in a variant, and patterns such as `*`.

**Select all alike** (`crates/app/src/alike.rs`) compares settings of the panel at the right. Only what is on the open
sheet can be selected.

Checked by the tests of both crates and `crates/app/tests/app/{even,replace}.rs`.
