# Smart part placement
Goal: very accurate, no LLM, one click without setup. Report numbers honestly, also where it loses.

## State (2026-12-25, all on main)
- `ecad-roles` (PR 35): what parts and nets are for, bonds such as "C1 steadies U1 pin 8".
- `ecad-arrange`: PR 57 the search; PR 70 new boards get an outline, connectors at the edge, holes in the corners; PR 89 longer search on small boards, fast signals weigh more, readable names; PR 112 routes its best layouts and keeps the best (`try_out`, `place_and_route`, because layouts with the same estimate differ by up to 25 vias once routed); PR 128 repeated sheets are laid out alike (`alike.rs`), equal knobs, switches and connectors stand in rows, very large boards faster.
- Commands: `ecad arrange BOARD -o OUT [--why] [--route [--seconds N]]`. With `--route` it finishes the board as `ecad make` does, says what is still wrong, and without `-o` it writes `BOARD-arranged.kicad_pcb`. Window: Shift M (`crates/app/src/lay.rs`).
- 12 KiCad demo boards, same router, connectors left in place: shorter tracks than the human placement on 10, all connected on 9. StickHub 1 of 226 open (human 0). RoyalBlue and Tiny Tapeout hit the time limit for both. Tables in PR 112 and 128.
- Boards of professionals, made from their schematic alone: numbers in [whole-boards](whole-boards.md).
- New boards are 1.6 times as large as their parts (`Options::room`), larger if that leaves something open, and smaller where that pays (up to 200 parts). People: around 1.8.
- The search for a smaller board (`place_and_route_from` in `trial.rs`) used to end at its first miss, so the size was luck: one board of 76 parts came out between 3168 and 4920 mm², with more layers often larger. Now up to 8 tries of 0.75, 0.86, 0.86 and 0.93 times the best area; what was too small twice is not tried again. The same board: 2378 to 2436 mm² with 2, 4 and 6 layers. It takes about twice as long. A board is worth more than another by the square root of its track cost times its area.
- The window ("Choose a layout", `lay.rs`) uses the same search and shows each better set as soon as it is there. What somebody picked stays. Each is finished as the command does it (`ecad_finish::complete`), so "No mistakes" is about the board one gets. Layouts with mistakes come last; the board as it was is not offered a second time.
- A finished board, or one with an edge (`try_all` is called twice in `lay.rs`): first layouts within that edge, where connectors, holes and parts that stand out over it stay (`stands_out`), and below them smaller boards with a new edge (`with_open_edge` in `ready.rs`; not if the edge has cutouts or if it or a part is locked). They are only offered if they save 5 % of the area or if not everything fits within the edge. Layouts with open connections are hidden as soon as there is a complete one (`Choice::is_offered`).
- Locked copper (`held.rs`): what joins two parts or more holds them where they are, what hangs on one part goes with it, and parts keep off all other. Before, stubs with ground vias that somebody locked stayed behind and made shorts. Tracks of other nets under the pads of a moved part are laid again as well.
- Loose print (`loose.rs`): a text or mark near a part goes along with it and keeps to its pin; one that moved parts lie on finds another place near its part; titles and logos go to the nearest free place, in pieces if they have no room together. What a text speaks of: parts people touch within 4 mm first, then a pin on a net of that name, then what is within 1 mm. Print faults with places alone, before and after: One-Air-Max 132 and 35, RoyalBlue 93 and 38, multichannel_mixer 12 and 3, StickHub 1 and 3, others the same.
- Small parts go to the back of a drawn board only if the front alone does not do (`Options::spills`), and no longer whenever they cover 75 % of it.
- A new board is then cut back to its parts and 1.25 mm around them (`cut_back` in `frame.rs`), where no part stands at the edge. Holes in the corners come along if they have room, and places counted from the corner keep it. A connector, a resistor and an LED get 9 × 6 mm instead of 14 × 10. Boards with parts at all four edges stay as they were; multichannel_mixer went from 132 × 94 to 122 × 86 mm.
- Logos and other parts that are only printed (`art.rs`) get a free place after the tracks: side by side if they can, near the edge, on the other side if theirs is full, never where an open mask would show copper of two nets. They may have a wished place too. Without room they stay where they were, and `build` says so.
- Capacitors go under chips with a field of pins, on the back. Numbers for this and for smaller boards: [whole-boards](whole-boards.md).
- Sockets: `edge.rs` finds the side that looks off the board. Example `edges` checks it on finished boards: of KiCad's own, 213 right, 26 wrong, 126 not found (these are mostly upright headers).
- `unit.rs`: the two connectors of one plug-in module (same large drawing, same origin) and the connector in the cage of an optical module move as one part. M.2 cards lie over the board, if nobody drew its edge.
- Boards of more than 400 parts get one layout, others three, and up to four rounds while connections stay open.
- Nets with 24 or more pins keep their tree when a few pins move (`congest/src/tree.rs`): the Thor baseboard is placed in 1 minute instead of over 3.
- Text that belongs to a footprint, such as the K of a diode, takes room like the part, and so do small marks beside the courtyard. Names that only touch a pad or a line count as a fault (`TOUCH` in `labels.rs`).
- Other parts stay on the front unless asked (`--both-sides`). Tried on its own where the back has parts already: no gain on the CM5 carrier, more open connections on the Thor baseboard (141 instead of 68, before there was room for vias).
- Room for vias (`way_out` in `problem.rs`): along the sides of chips with pins closer than 0.66 mm, and at the ends of parts with two pads. Left out if the parts then cover more than 55 % of a drawn board. It took the Thor baseboard from 103 open connections to 1.
- With the newer router (after PR 126) the mixer has 38 % less track than the human's, but 42 vias against 30. The other boards were not measured again.
- Alike channels cost 3 % more track on the mixer and 19 % on complex_hierarchy than free ones.
- Warmth (`heat.rs`): `ecad-bench` says how much heat each part makes at most, in 2 to 70 ms and without tracks. How much that warms another part comes from a thin sheet that loses heat to the air (K0), so it costs next to nothing in the search. Parts that mind it (`minds`): temperature, humidity and pressure sensors, voltage references, batteries, crystals, capacitors with a liquid. Hot parts also keep a little apart from each other. Parts with a bond stay together, however warm that is.
- Circuits that repeat without a repeated sheet (`circuits.rs`): starts at equal parts and follows signal nets of up to 6 pads and the bonds in all copies at the same time, as far as they are the same. What hangs on two copies belongs to none. It needs 3 parts, or 2 if there are 4 copies. Example `circuits` lists them for finished boards, and whether people laid them out alike: often they did not (vme-wren 4 × 120 parts: 12 of 357), so this is for looks, repair and equal behaviour, and costs next to no track.
- Each channel may be turned on its own, such as sockets at two edges. How far is read from the first part of the channel (`mates`, `along` in `alike.rs`).
- Metal shields (`shield.rs`), both sides if the outline given is too small (`FULL`, `LIGHT` in `problem.rs`), and footprints that draw the outline of the board: [whole-boards](whole-boards.md). Boards of other kinds are the best test: KiCad's demos showed none of these.
- Names are placed so that nobody takes them for those of other parts with the same letters (`MISTAKEN` in `labels.rs`): [printed-names](printed-names.md).
- Round boards, the smallest board, and whether the parts fit on a drawn one: [layouts](layouts.md).
- Nets that need a wide gap, such as the mains (`apart.rs`): [isolation](isolation.md).
- Places and heights that a person decides: [fixed-places](fixed-places.md).
- Points out of 10 (`review.rs`, `ecad judge BOARD`, and beside each layout in the window): ten habits of senior engineers, such as helpers at their pins, sockets at the edge, equal channels, marks the same way. It judges any board, whoever placed it, and says what keeps it from 10. 36 finished boards of professionals get 6 to 10. The search does not see the points, but it has costs for the same things, so they are a check for us and no proof. On 14 boards of professionals, placed again within their edge: 9.53 before these costs and 9.66 with them.
- Panels: channels with knobs, buttons or upright sockets (`Team.is_panel` in `alike.rs`) are never turned on their own, and equal knobs and sockets stand in rows across channels. Marked parts of one kind in a row look the same way.
- Parts keep 0.75 mm from the edge of a board (`OFF_EDGE`), sockets aside, and a socket that opens into the board costs extra (`SHUT` in `edge.rs`).
- Of several layouts that are routed at once, those that need twice the steps of the first complete one stop (`Race` in `ecad-compute`, `SLOWER` and `HARDER` in `trial.rs`). It counts steps and not time, so results stay the same on every computer. StickHub got 2 tries for a smaller board in 200 s before, and 5 now.
- Texts in copper make way like print does (`Loose`), but before there are tracks. pic_programmer within its own edge had 19 faults without that, and has none now.
- What a chip or a module is put on from above has no opening, however far its lever or its drawing reaches (`is_for_chips`, `BOARD` in `edge.rs`). Example `edges` on 42 boards: 131 right and 9 wrong, 12 wrong before. The GPS tracker went from 9.2 to 9.9 points.
- Tried on 2026-12-27 and dropped: pushing a finished layout together for a smaller board (parts end up without room, and it is hardly faster), half the search (3 to 10 % worse), 1 to 3 lines instead of 5 with more tries each (1 to 2 % better at most, within chance).
- With a time limit, sizes differ with the speed of the computer: 4980 to 5040 or 4368 mm² for complex_hierarchy. Compare code without `--seconds`.
- Ideas, not started: names placed alike in channels, room in a drawn outline for a connector's notch, more parallel work in the last steps on large boards, the holes that hold an M.2 card.

## Design
- `Problem` (parts as boxes and pins in 8 poses, raster of the board, bonds as weighted pulls) -> `State` (moves tried and undone) -> `anneal::search` -> `spot::make_legal` -> `tidy` -> `Proposal`; `labels` places the names when it is applied.
- Channels come from the footprints' `(path "/sheet/symbol")`: same last id, same footprint, and then from `circuits.rs`. Only the first channel is moved, the others follow.
- Wires are judged by `ecad-congest`. `Net.extra` makes fast, switching and antenna nets count more; the kind comes from `ecad-intent`. A move takes 5 to 10 µs.
- What helped most in tuning: a temperature that falls by a fixed curve (not the Lam schedule), overlap cheap at first and dear at the end, worst lines continuing from better ones, and more tries on small boards (nothing gained on large ones). The mix of move kinds hardly matters.
- Courtyards may touch. Parts are compared as upright boxes, so round outlines take up to 6% more room.

## How to check
- With real tracks: `cargo run --release -p ecad-arrange --example routed -- ROOT crates/arrange/boards.txt --seconds 60 --save DIR [--only NAME]` (ROOT is KiCad's source folder). It routes the human placement and ours ("fixed" keeps connectors and holes, "free" moves all). Takes about 25 minutes. Boards that hit the time limit are not a fair comparison.
- Points, quick: `cargo run --release -p ecad-arrange --example score -- --seeds 2 BOARDS` places boards of professionals again and compares; example `review` judges them as they are. Judge the finished boards too (`ecad judge`), and compare sizes only when nothing else runs, as `make` has a time limit.
- Estimates only, quick: example `against_people -- BOARDS`. Length estimates are within about 2% of routed ones.
- KiCad 11 `pcb drc` on the output: look only at errors between two different parts that moved.
- StickHub is an outlier: its human layout has 116 overlapping courtyards and chips at 45 degrees. We keep courtyards legal and lose there.

- Layouts are compared once their fast lines have their lengths (`with_lengths` in `trial.rs`, by `ecad-tune`). One where some cannot get them loses, and another is searched first, then a larger board.

## Who uses it
- The window calls `arrange`, `place_and_route_from`, `adapt` and `old_tracks`; the EMC guide calls `place_near`.
- Boards where our placement routes worse than the human one are good cases to calibrate `ecad-congest` with.
