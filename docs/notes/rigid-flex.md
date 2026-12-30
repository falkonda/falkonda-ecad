# Boards that bend

Crate `ecad-flex`, command `ecad flex`, page `crates/app/src/bends.rs` (`Command::Flex`). Began on 2026-12-30.

## How it is kept
- KiCad has no such thing, so all of it is **rule areas with names**: `Flex 1`, `Bend 1: 90° down, radius 2 mm, moves`,
  `Stiffener 1: FR4 0.4 mm`. KiCad 11 keeps names and corners, and its DRC, our router, fills and placement respect the areas by
  themselves. `names.rs` reads and writes the names. A name that is nearly one (`Flex connector`) means nothing.
- An area forbids tracks and copper on the layers that end there. `settle` makes `Flex 1 edge: no vias` and `no copper` around where it
  goes over into the rigid part, and gives bends their width. **Whoever changes a board has to call it**; `change.rs` of the
  app does (`take_along`). `is_unsettled` tells quickly.
- A board whose insulation is all film (`Polyimide` and the like in its stackup) is flexible all over and needs no area.

## How it is folded
- `fold.rs`: the board without the strips of its bends falls into pieces. The largest rigid one is held. `Strip::curl` bends around a
  cylinder; the middle of the film keeps its length. `Fold::stuck` are bends that don't go across, or rings that don't close.
- `ecad_space::Folded` makes plates of it: pieces, slats of 10° for the picture (their normals make them look round), stiffeners. Only
  places change while it folds. `Renderer` gets the plates as members 1 and up, all parts stay with member 0.
- `ecad_step`: bends are true cylinders if their strip is a plain rectangle, or else slats. Options `fold`.
- `ecad_space::touching`: parts against what does not hang on the same piece, by triangles, seen from one of the two so that boxes are
  tight. `Thing` and `clash` are also used for several boards (`ecad-together`). Bends that move are looked at at 25, 50 and 75 %, too.

## Where the numbers are from
- Radius, times the thickness (`limits.rs`): 10 for one or two layers, 20 for more, 6 and 12 as the least; 100 to 150 when it moves:
  jlcpcb.com/blog/flex-pcb-bend-radius after IPC-2223, pcbway.com/fpc-rigid-flex-pcb.html, Epec. Holes 1.5 mm from a bend, stiffeners
  0.5 mm: the same page of JLCPCB.
- Holes 1.27 mm and outer copper 0.64 mm from where the film begins: Epec, and Cadence's list after IPC-2223E.
- Film: copper, cover film, stiffeners and limits: jlcpcb.com/capabilities/flex-pcb-capabilities. PCBWay's and OSH Park's
  limits: pcbway.com/fpc-rigid-flex-pcb.html, docs.oshpark.com/services/flex. All read on 2026-12-30. AISLER's pages say nothing about film.
- Film without glue: Dk 3.4, loss 0.002, as DuPont says of Pyralux AP (dupont.com/products/pyralux-ap.html). Those of the film with
  glue (bondply, coverlay: 3.4 and 0.02) are from memory; JLCPCB says 3.0 to 4.0 for glue.

## Factory files
- What `check` calls an error is asked about before the files are made (`About::Bends` in `crates/finish/src/doubts.rs`).
- Gerber: `crates/fab/src/gerber/flex.rs`. The function of these files is `Other,…`, as Gerber knows no names for them.
- Drawing: `crates/drawing/src/bends.rs`, a sheet of its own.
- ODB++: film has `FORM=FLEX`. Version 8.1 also knows areas, bends and stiffeners as kinds of layers, but that part of its
  description could not be read, so they are not written. IPC-2581 has one stack for the whole board; its zones are missing, too.

## Not proven, and missing
- No factory has made a board from these files yet, and none of the public ones was tried
  (kicad.org/made-with-kicad/categories/Rigid-Flex lists some). All boards of the tests are made up.
- Coverlay is not drawn. Factories make it from the flexible area.
- Traces in a bend are not made round or staggered by themselves, only told. Copper fills in a bend can't be hatched on their own.
- Thickness of glue under stiffeners is not counted.

## How it is checked
`cargo test -p ecad-flex`; `crates/cli/tests/flex.rs` goes from a rigid board to a routed neck and has KiCad's kind of checks on it.
`crates/space/src/touch.rs`, `folded.rs`, `crates/step/tests/board.rs` (volume and size of the folded film),
`crates/fab/tests/flex.rs`, `crates/drawing/tests/drawings.rs`, `crates/app/tests/app/bends.rs`.
`cargo run -p ecad-render3d --example shot3d` draws a folded board without the window.
