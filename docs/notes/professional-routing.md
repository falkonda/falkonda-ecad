# What professionals do and the router can't do yet

Counted on boards that people routed: `habits BOARD...` (example of `ecad-autoroute`) prints it for each board and says how
many have what. 2026-12-28: 47 boards, those of the usual test set and four large ones (Thor baseboard, vme-wren, two others);
19 have two layers, 28 more. "Ours" is the same count on what our router makes of the usual set. Two boards of the set are
there twice under another name, and all are open designs: phones and the like, where blind vias are usual, are not among them.

| What | 2 layers (19) | More (28) | Can we? |
| --- | --- | --- | --- |
| Areas of copper for supplies on outer layers | 8 | 17 | Yes (`supply-areas.md`). Not yet for the switched node of a converter |
| Tracks side by side, at least 15 % of all length | 9 | 21 | By chance: 21 % of our length lies so, 23 % of theirs. No bus is laid as one |
| Curved tracks | 3 | 11 | No. Mostly in evened lengths |
| Thin necks at pads | 4 | 9 | Yes |
| Three or more sizes of vias | 1 | 8 | Two for each class |
| Areas with rules of their own | 2 | 6 | Small vias and gaps yes, widths only as thin as the area allows |
| Teardrops | 2 | 4 | Drawn after routing, not planned for |
| Vias in small pads | 1 | 4 | Yes, if wished |
| Thin only between the balls of a chip | 0 | 3 | Yes |
| Blind or buried vias | 0 | 2 | Buried ones between lasers, where nothing else has room |
| Laser vias | 0 | 1 | From outside to the next layer and the one below it, also on top of each other, where nothing else has room |
| Bare tracks for more current | 1 | 0 | No |

What cannot be counted on finished files, or not yet: circuits that are equal and laid alike, vias drilled out from behind
(KiCad 10 and later has a field for it), and the way back of fast currents (`TELL=plane-gap`
of `quality` and the ground vias of `stitch.rs` look after that).

## Order of work
By how often it matters, and how much worse a board is without it:
1. Blind, buried and laser vias. Done where a connection has no way otherwise. Next: fewer layers or a smaller board because of them, and one laser through two sheets.
2. Areas of copper for supplies. Done after routing, where room is left. Next: planned before the tracks, so that these leave room, and where many vias have to lead into them.
3. Buses as one: lines of the same bus side by side, in order, changing layers together.
4. Equal circuits laid alike (channels, phases, memories).
5. Gaps and widths for each rule area. Gaps are done, also for tracks that only reach into one. Next: wider tracks where an area asks for them.
6. Curves in evened lengths, room for teardrops, vias drilled out from behind.

Vias in pads and necks are done and only need to stay so.
