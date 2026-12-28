# Vias that end inside the board
Blind vias start outside, buried ones lie inside, and laser vias (KiCad's "micro") go through one thin sheet. They leave
room on the other layers and make a board dearer.

## Decisions (28 December 2026)
- **The best board is the default.** So the autorouter may use short vias where they are a clear, measured gain: a connection
  that has no way otherwise, fewer layers, a clearly smaller board. Never for a tiny one. It then says that they are there, why,
  how many and what they ask of the factory.
- A person can say: never, at most so many, only at some parts, only in some areas. Kept in the project as `ROUTE_SHORT_VIAS`
  (`no`, or `most 2; at U1 U3; in 10 20 40 50`), read by `ecad_autoroute::wishes::ShortVias`.
- By hand, vias go through the board until a person says "To the next layer".
- Prices are rough (`Pressing::price`), and only for laser holes. They come from one maker's page
  ([Atlas PCB](https://atlaspcb.com/blog/hdi-pcb-cost-1n1-vs-2n2-buildup-pricing), read on 28 December 2026; for 10 boards of 8 or 10 layers): one more
  round of pressing 30 to 45 % more, two more 90 to 115 % more. Without another round it is less than the first, so "up to about a third" is
  our own reading. Other makers' pages only say that it costs more. Drilled short vias get no figure.

## What a factory can make (`ecad_stackup::Pressing`)
- A drill goes through all that lies under it. So a blind or buried hole is drilled while only its layers are pressed together. What
  can be made is always packs of layers inside of other packs. 1 to 2 with 2 to 3, both drilled, can't be made; with a laser for
  the first it can.
- A laser needs its first layer to be the outer one at that time. `packs_for_laser` tries all packs, those in the middle first.
- `presses`: how often one after another. A pack of two layers around a core costs none, as that sheet is bought like this.
- `faults()` are doubts before the files are made (`About::Holes`), `says()` is one line for people.
- `short_vias(&board)`: the kinds that a router may use, which all go together. Empty if no laser gets through the outer sheets.
  `for_lasers(&board)` then has a build with thin ones. What JLCPCB builds of four layers when nobody asks has 0.21 mm there, too much.
- Limits of holes are those of JLCPCB's help page on HDI boards, December 2026: insulation up to 0.127 mm, no hole deeper than wide,
  0.15 mm more copper than hole.

## Laying by hand (`ecad_route`)
- `Wish::short_vias` chooses kind and size: next layer from outside through a soft sheet is a laser via, as wide as it is deep, and
  otherwise a drilled one. A via size chosen in the panel is for drilled ones only.
- `V` goes to `next_for_tracks`, which leaves planes out; choosing a layer goes to that one.
- As a command: `ecad track BOARD U1.3 "120,80" via In2.Cu ... --short-vias`.

## Checked
The drill files of a board with a via from layer 1 to 2 are the same as those of KiCad 11.0.0-rc1, line by line (2026-12-28).

## Next
- `LAYS_SHORT_VIAS` in `wishes.rs` turns the questions in the window on, once the router lays them. Then add them to the guide.
- The autorouter uses them (its thread). The result beside the same board with normal vias, one click apart.
- Laser vias on top of each other or on buried ones, through more than one sheet; choosing the kind of a via that is there.
- Boards made from a schematic: a build with thin sheets where that saves layers.
