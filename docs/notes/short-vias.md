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
  Laser holes from the second to the third layer (and at the back) come along if that sheet is thin and soft: the layers between are pressed
  before the outer ones for the buried holes anyway, so they cost no more presses. Then the drilled holes only join what lies between all laser holes
  (3 to 6 of 8 layers, not 2 to 7), as engineers have it on the UNO Q: they leave the second layer free, where the laser holes stand close to each other.
  `for_lasers(&board)` then has a build with thin ones. What JLCPCB builds of four layers when nobody asks has 0.21 mm there, too much.
- Limits of holes are those of JLCPCB's help page on HDI boards, December 2026: insulation up to 0.127 mm, no hole deeper than wide,
  0.15 mm more copper than hole.

## Laying by hand (`ecad_route`)
- `Wish::short_vias` chooses kind and size: next layer from outside through a soft sheet is a laser via, as wide as it is deep, and
  otherwise a drilled one. A via size chosen in the panel is for drilled ones only.
- `V` goes to `next_for_tracks`, which leaves planes out; choosing a layer goes to that one.
- As a command: `ecad track BOARD U1.3 "120,80" via In2.Cu ... --short-vias`.

## In the autorouter (`crates/autoroute/src/short.rs`)
- `Allowed::of` takes the kinds from `short_vias(&board)`, the sizes from there or the rules, whichever is larger, and the person's wish. It is
  part of the `Plan`, as tasks are made anew from it.
- All is routed without them first. Unless the board is full (below), only what stays open is tried again with them (`Router::go_less_deep`), also what has no way at all with
  plain vias. If that connects nothing more, all goes back. So a board that has room never gets one, and each one that is there has a reason.
- When: at the end of a try, before the tracks are drawn; with fast pairs, as soon as moving them left no fewer connections open six times
  (`IN_VAIN` in `with_pairs`), or once above 1,000 connections. There one such move takes minutes, so to wait longer means that the time is over first. A later try that
  connects all without them wins.
  Also above 1,000 connections, if the plan already had no way for all, what fights at the end takes them right away (`settle_less_deep`), without the other
  tries before it. On vme-wren those tries took so long that the time was over before the first short via.
- In the search they are kinds 2 and up beside the usual and the small via (`Task::shorts`), three times as dear, each with a map of its own that only
  has walls on the layers it joins. Pairs don't use them. Laser vias may be in every pad that is soldered, small capacitors too, as the factory fills them anyway.
- **Stacks**: two laser holes on top of each other (1 to 2, 2 to 3) are one kind of their own, which costs 1.7 holes. Ways of both sides of such a kind may also
  meet at one place. They are written as two vias with "filling yes", and so is a laser via in a pad. Older files than 20250228 can't say it, and get none.
  Not if a rule says `microvia_stack_depth` 1.
- **Full boards** (`fills_up` in `route`): if a quarter of all wires, but at least 50, have no room after 8 rounds or no way at all, vias through the
  board are too large for it, and all nets may take short ones from then on. They cost 0.6 of a usual via then: the factory's extra steps are paid
  once, however many there are, and two short ones block less than one through all layers. No connection is to blame alone, so `Gain::connections` is 0
  and `told` says that the board is too full. Not with `most`. On the Rex 489 of 1,641 wires fought after 8 rounds. With this 31 did after 20, without
  it 355, and the plan took 5 minutes instead of 17.
  The same above 1,000 connections if after 12 rounds more than 70 % of what fought after 8 still does. On vme-wren 410 wires did (463 after 8). After 22 rounds
  it were 31 with short vias and 215 without, and 4 connections stayed open in the end instead of 13.
  Above 4,000 connections after 4 rounds already, if 15 % of all wires have no room by then. A round takes a minute there.
  On any board right after the first round, if more than 10 % of all wires have no way at all (`NEVER`). The 0.4 mm balls of the UNO Q leave no room for a hole through
  the board: 1,224 wires. Compared there with waiting for round 8, both after 16 rounds: 321 s and 292 s, 128 and 153 wires that fight, 10.4 m and 11.3 m of track.
- A board above 1,000 connections that is complete keeps the short vias it got. To try other prices for vias takes many minutes there and never saved all of them.
- **Sizes**: rules of a project for vias mostly mean those through the board, but KiCad holds them against all. So `Class::shorts` has a size for each class that
  fits everywhere, in all areas with a name, too. vme-wren asks for 0.4 mm with a hole of 0.2 under its large chips; before, 108 laser vias were smaller. A smaller one
  outside of such an area is not tried yet.
- `most` goes net by net and takes a way back that needs too many.
- `Outcome::short_vias` has the vias and won connections of each net, `short::told` makes a line of it, for the command and the window. A finished
  board only has `told_of`.
- Trap: a project that KiCad made says "core" for the outer sheets if nobody chose a stack. Then no laser gets through, and none are used.
- The window keeps the board that the tracks were laid on (`Short` in `auto.rs`), so *The same with normal vias* begins there and not with the
  finished board. One undo leads back to the board with short vias. The wishes of the project stay as they are.

## Checked
The drill files of a board with a via from layer 1 to 2 are the same as those of KiCad 11.0.0-rc1, line by line (2026-12-28).

## Next
- Fewer of them on full boards: 2,103 vias on the Rex, people have 1,886. Buried ones are as wide there as the rules ask of vias through the board.
- `LAYS_SHORT_VIAS` in `wishes.rs` is on. The questions of the window belong into the guide.
- Laser vias on top of buried ones, or through two sheets at once; choosing the kind of a via that is there.
- Boards made from a schematic: a build with thin sheets where that saves layers.
