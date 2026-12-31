# Rules, shapes, copper fills, design checks
Order: `rules`, `shape`, `connect`, `fill`, `drc`.

## State
- 2026-12-25: on main are `ecad-rules` (PR 5), `ecad-shape` (PR 11: outlines, distances, board edge, courtyards), zone settings in `ecad-board` (PR 14), `ecad-connect` (PR 17: what touches what, nets settled as KiCad does on load; PR 71: `Network::gaps`, open connections), `ecad-fill` (PR 59: zone fills; PR 111: a refill remembers which pads and vias a zone joins). The design rule checks (`ecad-drc`) have their own note: `design-checks.md`.
- `ecad_fill::refill(board.clone())` finds the copper; `Refill::store` puts it into a board as one step that can be undone, `Refill::show` only into the lists of a copy. Under 1 s for most boards, 6 to 18 s for the largest. Each zone is filled as soon as those are done that it keeps clear of, those with the longest chain of others behind them first (`order.rs`): vme-wren takes 18.4 s instead of 28.0 on four cores. Teardrops are made anew before, see below. Not there yet: filling only some zones.
- `ecad_shape::Places` answers rules about areas and courtyards; pass it instead of `NoShapes`. Make a new one after items moved.
- `fromTo()` holds only if the rules are asked with `ecad_connect::WithPaths`, which knows the ways between pads; `ecad-drc` does so. Other answers about shapes come from `Places` inside it.
- The router must use `ecad-rules` and `ecad-shape`, not its own outlines.
- The schematic rule check (`ecad-erc`) has findings of the same shape as ours.

## How they are checked against KiCad
- `ecad-compare --rules [--saved DIR] BOARDS`, and `--fills` for nets, connections and zone fills. Both need a KiCad 11 built with `crates/compare/kicad-probe.patch` (for KiCad master 66dc8bce). The patch makes `kicad-cli pcb drc` write its answers instead of a report.
- Building KiCad's command line alone takes about 1 hour on 4 cores: targets `kicad-cli pcbnew_kiface`, and `eeschema_kiface` (504 more files) to compare boards with their schematics. Run it with `KICAD_RUN_FROM_BUILD_DIR=1`.
- All 472 boards: about 4 minutes to ask KiCad, 12 to 40 seconds to compare with saved answers. `plugins/fakeboard.kicad_pcb` does not load in KiCad.
- 2026-12-25 rules: 67.8 million answers the same, 12,919 different, nearly all by 1 nm or in where a marker goes.
- 2026-12-25 connections: 386,398 nets the same, 512,433 connections the same, 9 different. Fills: all 6,640 the same, point for point.

- `--teardrops` compares boards after a refill of everything. `cargo run --release -p ecad-teardrop --example everywhere -- SEED BOARD...` first switches teardrops on at every pad, via and track end, each with another shape, as few boards have any. 2026-12-25: 471 such boards with 73,104 teardrops, all the same in shape, order and copper, and so are the zones around them.

## Teardrops (`ecad-teardrop`)
- Each pad and via says in the file whether it wants some and of which shape (`ecad_rules::TeardropStyle`), the project says it for track ends (`Settings::teardrops`). `find` gives them as `Flare`s, `ecad_fill::refill` turns them into zones, fills them with all others and keeps those that are as before.
- Tracks come in the order of their ids, and each teardrop leaves room for those before it. If the full width does not fit, it takes the widest that does.
- A pad may want none where a zone joins it with the track. That is only known once zones are filled, so such teardrops are a `Doubt` until then.
- `are_made` is false for files up to KiCad 7 and for those with `legacy_teardrops`: there they are drawn by people and stay. Boards of other programs get `legacy_teardrops` if they come with teardrops.

## Wanted differences to KiCad
- If the mask opening over a teardrop falls into two pieces, the largest is kept. KiCad writes the first one, which can be a splinter.
- Teardrops know the nets that a net tie joins. KiCad knows them only after the first fill since a board was opened, and leaves out some teardrops until then. (The probe patch tells it at once.)
- Rule areas that forbid vias forbid all of them. KiCad 11 forgets blind, buried and micro vias.
- The order of equally strict net classes is not compared; KiCad leaves it open.
- A knocked out text box counts as solid. KiCad counts only its text and border, and also counts a border that is not shown.
- Whether some pairs of arcs touch depends in KiCad on where they lie in its memory (the 9 above).
- Round corners around copper areas, teardrops and pads of any shape keep the whole clearance (`Corners::RoundOutside`). KiCad rounds the number of their straight sides to the nearest, so a corner can lose more than the `max_error` added for it. With `max_error` 0.01, as in KiCad's demos, two zones then end up 0.2999 mm apart instead of 0.3, and its own check reports that. We add one side where it matters: 2 of 6,604 fills differ. Filling such a board in KiCad brings the fault back.

## Good to know
- `Checker::looks` says how the conditions of some kinds of rules see one item (`Looks`), and which nets they name together with its own. Items that look alike get the same answers, so the router asks once for all nets that look alike, and one by one only for those that a rule names together. It gives nothing if a rule compares two items. What rules say about the two lines of a pair between themselves is left out: ask for that with the pair.
- `Checker::at_place` works out once what rules about areas say to items at one or two places. What is left of the conditions (`Rest`) is asked for each net. Without it, the router needed minutes to start on boards with a hundred areas and a thousand nets.
- Parts of a condition that only ask what nets are called are answered from a table (`named.rs`). Boards from Allegro name hundreds of nets in one rule.
- Boards from other programs come with more than a thousand rules. With 24 rules of a kind or more, `crates/rules/src/sort.rs` remembers which of them can hold for two sorts of items at all (pad, via, track, net classes, layer). A new function or property in conditions that only depends on that belongs into `Expr::is_about_sorts`; leaving it out costs time only. The VCU118 board from Allegro (1,300 rules, 117,000 tracks) takes 17 s, 131 s without.
- Centres of nearly straight arcs end at 2.1 m, as in KiCad. Two of them can be too far apart for `i64` once squared: use `distance_sq`, which stops at the largest number. `CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=true` with a target directory of its own finds such places on all boards in a minute.
- `clipper2-rust` must stay at 2.0.0: KiCad comes with Clipper2 3.0.0, which is that version. Later ones give other points.
- KiCad changes nets of tracks and vias to those of the pads they touch before it checks a board, so nets in broken boards differ from the file. `ecad_connect::settle_nets` does the same.
- `kicad-cli pcb drc --refill-zones` makes teardrops anew before it fills.
- KiCad cuts the direction of a track to whole numbers when it looks whether the track only grazes a pad. So only tracks along an axis can graze, and slanted ones always get a teardrop. We do the same.

## Rules changed by a person (`ecad_finish::Sizes`)
- `ecad rules BOARD` and the page "Rules of this board" change KiCad's own fields in `.kicad_pro`: net classes, their patterns, and the limits. Boards of KiCad 5 with rules in the board file can only be read; it says so.
- `Board::set_beside` keeps changed settings in memory with a step of undo. `Beside::is_set` means a person set them: then saving writes all of `net_settings` and all limits, otherwise only what a new board needs.
- A size below its limit takes the limit down with it and says so. A via no wider than its hole is refused.
- `Sizes::put` writes the sizes that held before into the text variable `ROUTE_OLD_SIZES`. Without it, "Start over" took tracks of the former width for tracks that somebody made wide on purpose, and laid them as wide again. Rules changed in KiCad don't leave that trace, so there the old widths still come back.
- `factories.rs` holds what factories make, read on 2026-12-27 from their own pages: jlcpcb.com/capabilities/Capabilities, www.pcbway.com/capabilities.html, docs.oshpark.com/services, and for AISLER community.aisler.net topics 3732, 3733 and 3735. Read them again now and then, and change `read` with them. `Dearer` is for sizes that work but cost more; `Limits` for limits of the check that allow more than the factory does, though nothing may use it.
- `suits.rs` (`ecad factory`, "Who can make it" on the page for factory files) judges what is on the board, not its rules: one run of our check with the widest limits of all factories, then each factory takes what is below its own. The largest board and whether it makes vias that end inside are in `factories.rs` too. A row "outside its limits" is no refusal: factories make some boards beyond their pages if one asks. Prices are only said where a page gives them (JLCPCB, second side for assembly).
