# Part library

- Goal: a very large library inside the app, no service of another company, fast search or an easy way to add everything missing. Only ship data whose licence allows it.
- On main 2026-12-25 (falkonda pull request 65): `crates/library/data/parts.pack`, 22,946 symbols and 15,476 footprints of KiCad's libraries (CC-BY-SA 4.0 with exception; licence and credits beside it). KiCad need not be installed. Not in the pack: 3D models, `Simulation_SPICE.sp`, ids inside footprints.
- Code: `ecad_library::pack::built_in()`; `Libraries::for_project` includes it (`Places.built_in`); search in `search.rs` (`Searchable`, `Query`). A wrong digit is never accepted as a typing error.
- Our own parts, made from data sheets: `crates/library/data/sheets.pack`, see [datasheets](datasheets.md). `pack::built_in()` has both, `pack::of_kicad()` only KiCad's, which is what to compare with.
- Rebuild the pack: `cargo run --release -p xtask --features pack -- pack SYMBOLS FOOTPRINTS` with clones of gitlab.com/kicad/libraries. It compares every part with its source.
- Crate `ecad-package`: datasheet dimensions to a footprint (PR 68). Check: `ECAD_PACKAGE_DATA=<kicad-footprint-generator>/data/package`, ignored test `against_kicad`; 522 of 533 have the same pads as KiCad's. With a small pitch the contacts at the corners of a QFN lose the corner beside the next side, so that 0.2 mm stay between them, as in KiCad.
- Same crate, PR 74: pasted pin table to a symbol (`PinTable::read`, `Symbol{..}.make()`). Pin kinds come from names learned from KiCad's own parts (`examples/learn.rs`): with half the libraries held back, 58 % of pins had a known name and 92 % of those were right. Unknown ones must be shown to the user.
- Crate `ecad-parts`, PR 81: downloaded zip or files, KiCad 5 `.lib` included, into the user's own library `My_Parts` in `~/.local/share/ecad/parts` (`Found::open`, `Store::of_user().add`). Check: ignored test `symbols_are_those_of_kicad` with `ECAD_OLD_SYMBOLS`, `ECAD_NEW_SYMBOLS`; 16,147 of 16,348 equal KiCad 11's conversion.
- PR 85: "4k7 0603 1%" in the chooser gives value, footprint, order number (`ecad_library::passive`). Order numbers only for Yageo RC_L resistors, 0201 to 1210, 1 % and 5 %; no rule for capacitors or inductors was checked, so they get none. Stock is not known.
- Libraries that are folders are read file by file: 22,839 own symbols took 0.95 s and 334 MB.
- Crate `ecad-models`: 7,255 of KiCad's 3D models in 14.7 MB (`crates/models/data/models.pack`). Rebuild: `cargo run --release -p xtask --features pack -- models <kicad-packages3D>`, about 17 min on 4 cores; a few large Würth coils take minutes each.
- Crate `ecad-casing`: true 3D bodies for parts made from dimensions, see [board-3d](board-3d.md). The form asks for the gap below the body and the thickness of the leads too; without them usual ones are taken.
- `crates/space/src/made.rs`: estimated bodies for footprints without a model. Check: `cargo run --release -p ecad-space --example made -- 12` (74 % of heights within 10 %).
- `ecad_schematic::Pairing`: pins without a pad; 78 of KiCad's 18,242 symbols with a footprint have some. The chooser warns.
- PR 113, 119: `ecad parts find|add|make|packages`; in the window `add_parts.rs` (dropped files) and `make_part.rs` (form). Questions per package: `ecad_package::Form`. Altium and Eagle libraries work (tested end to end), EasyEDA Standard since PR 140; EasyEDA Pro since PR 147, all through `ecad_formats::read_library`.
- PR 151: the own folder can hold several libraries besides `My_Parts` (`Store::library(name)`); imported folders of other programs land there.
- Plan: one place to manage own parts (all own libraries, not only `My_Parts`); more open sources. PR 121: sides with places without a pin (SOT-23 with 3 or 5 pins); 529 of 541 now equal KiCad's. From 2026-12-26 `Form::Tab` (TO-252, TO-263, SOT-223, SOT-89) and `Form::Upright` (TO-220, TO-247, TO-92); compared by hand with KiCad's nine: same places, leads a little narrower (IPC). `Form::Joined` is for power MOSFETs of 5 × 6 mm (PowerPAK, TDSON, WPAK): the metal is one with the second row of contacts and has the first number of that row, or all have the number in `joined`. `first` of `Form::TwoSides` is a wider first lead that stands nearer to the middle (SOT-143; same places as KiCad within 0.02 mm), `turned` of `Form::NoLeadTwo` a metal area turned by 45° between four contacts that lose a corner (DFN 1 × 1 mm; written as pads of a free shape, 0.15 mm of room in KiCad 11).
- Pictures without a window (`shot`) need the apt package `mesa-vulkan-drivers`.

## Electrical figures
- `crates/library/data/facts.txt` holds what data sheets say in numbers, one line for each part, in the form that its head explains. `ecad_library::facts(names)` finds the line with the longest start of a name that fits. The field `Figures` of a symbol or footprint has the same form and counts first (`facts_of`), so parts made from a PDF bring their figures along and a person can change them.
- Only what a sheet says goes there, with the sheet and the page. `ecad-bench` takes its models from it, and calls all other figures not checked.

## From an order number to a part
- Most makers forbid programs to fetch their data sheets, but everyone may read them. So `ecad parts get TPS54331DR`, and "Find its datasheet" where one chooses a part, open the page in the browser of the person. They save the PDF as always, the program sees it in their folder for downloads and makes the part. The program itself fetches nothing: keep it so.
- `ecad_parts::sheet`: the address (`page`: DuckDuckGo among PDFs, at the maker's site where the start of the number names only one maker), `is_order`, `downloads`, `Awaited` (gives a file once it has stopped growing). A sheet about something else is told and the wait goes on.
- Tested with folders and a small PDF written in the test. Not tried with a real browser, nor on Windows or macOS.
- `ecad_datasheet::make::ordered` takes the parts that the order number means: by the name, then by the package and number of pins in the row of the sheet where that number stands. Several come if the sheet doesn't tell them apart, and the person picks one. Example `orders` compares it with a maker's list.

## A small program, parts on demand (26 Dec 2026)
- Done: `ecad_library::outside` (`Outside::of_user`: add, remove, all) with packs from `https://` or a file, in `packs/` beside the own parts. Of a pack only the beginning is loaded (header, check sums, index); a piece comes when a part of it is taken, is checked and stays. Libraries of packs have `Scope::Outside` and come last, so nothing in a pack can take the place of a library that is there already. `Library.pack` says where a library that is not files is.
- `ecad parts packs [add|load|remove]`, `ecad parts share` (`Store::share`). A shared pack has the 3D files inside the footprints (`kicad-embed://`, KiCad's own way) and no path of this computer; what had to be left out is told.
- The feature `net` of `ecad-library` brings `ureq` with `rustls`; only `ecad-cli` and `ecad-app` switch it on. `rustls` uses `ring`, which has C and assembler inside: the cryptography in pure Rust is not checked by anybody yet. Test: `cargo test -p ecad-library --features net --test outside`.
- `Packer::write` gives the new form with check sums. The packs of the program are still of the old one, which has none, until they are made again.
- Trap: KiCad 11 calls a footprint unreadable when a file inside it lacks the length in its Zstandard frame, which `ruzstd` leaves out. `embed_model` in `ecad-project` writes it. Checked: KiCad 11 exports a board with such a part, its 3D body included.
- In the window (`add_parts.rs`, `parts.rs`): a `.pack` file is dropped or chosen, or its address is pasted where one looks for a part; then one line says how many parts it has and under which licence. A dropped file is copied whole, of an address only the beginning is loaded. A part of a pack is never loaded where the window is drawn: `Chooser::waits` holds it until its picture came, and the window hangs it on the pointer then. If it can't be loaded, the window says why and stays open, and Enter tries again.
- Trap: `Shelf::is_elsewhere` is true also for a part that was loaded before, since it still has to be read. So all parts of packs go through `waits`, which takes a moment only the first time.
- Projects open anywhere (`ecad_library::kept`, `ecad_parts::keep`): on saving, the window copies the symbols and footprints that the design has from packs, from the user's own libraries and from ours into `parts/` of the project, with a line for each library in the project's tables. 3D files go into the footprints. KiCad's libraries and those of the user's own tables are left out. `ecad make` does it too, `ecad parts keep` on its own, and the preferences can switch it off.
- The copies keep the name of their library, so nothing in the design changes. The description in the table says where they are from (`Kept with the project, from pack …`, `own parts …`, `the program`). `Library::kept` holds them beside the library of the same name. On the computer they are from, the library counts and the copies are renewed on saving. Elsewhere the copies count, since everybody's own library is called `My_Parts`. The number of the own parts is random and lies in the file `number` beside them.
- Copies that are not used any more stay, nobody deletes them yet. If a second person adds parts of their own `My_Parts` to such a project, these go into the same folder and count as copies on both computers, so later changes to them don't come along by themselves.
- "Update the board" loads footprints of packs in the background first (`carry.rs`). An address that could not be reached is let be for a minute, so that many parts don't wait one after the other; whoever takes a part asks again at once (`outside::try_again`).
- The list of packs and "Share them" are in the window, see [app-window](app-window.md).
- Next: several computers with one pack.
- Known limits: the index of all packs is in memory and is read at the start. To `read_symbols` of a library outside loads all of it; the electrical checks read single symbols. A part that is on a board 50 times has its model 50 times in the file, as the model is in the footprint.
- Of chips that fit a search equally well, the package that is easiest to solder comes first (`toil` in `shelf.rs`): legs, then holes, then pads below, then balls.
- Aim: the library may grow without end while the program stays small. Common parts are in the program, all others are in packs outside. The search shows both, and a part that one picks is fetched by itself, without a question or any setup.
- Measured: symbols, footprints and 3D bodies in the program take 22 MB together (KiCad's parts 6.7, its 3D models 14.7, our 2,986 parts 0.6). Our parts need about 250 bytes each, of which 17 are for the search. So a million parts would be about 250 MB, and what the search needs of them 17 MB.
- The form of `pack.rs` fits already: the index comes first, and each piece (about 80 KB) is compressed by itself. A program can ask a server for only the index, later for one piece.
- Where: files of a GitHub release (at most 2 GiB each and 1,000 in a release, no limit for traffic by its documentation); one answered a request for a part of a file in 0.4 s. GitHub Pages is smaller: 1 GB, 100 GB a month.
- Whole packs can be loaded for work without a network, and people can make packs of their own. Parts in use are kept with the project, so a board opens anywhere.
- KiCad's parts stay in a pack of their own, with licence and credits in the same file (CC-BY-SA 4.0 with its exception): a collection handed on must keep both. Ours never go into the same pack.
- A pack needs a check sum per piece, a version, and an address that can be changed. Nothing about the person or the project is sent, only which piece is wanted.

## The public collection (`crates/collection`, repository falkonda/parts, window `give.rs`)
- One file for each symbol, footprint and 3D body, in libraries named after the maker, so a pull request can be read. 3D files are named by `${FALKONDA_PARTS}/Maker.3dshapes/x.step`; the pack has them inside the footprints.
- A person gives a part from the window or `ecad parts give`: the same check as in the repository runs first (`Gift::check`), a zip goes to the downloads, and a GitHub form opens. A program there makes the pull request from the form. Nobody needs Git.
- `ecad-collection check | collect | pack | request` is what the repository's Actions run, built from the commit of this repository that `.github/falkonda.txt` there names. Move that commit when the check changes.
- What the check can't see: two pin names that were swapped. That is why the pull request shows the pins as a table to compare.
- A new pack is made after each merge, with a small file `newest.txt` beside it that names it. `Outside::follow` asks for that at most once in 20 hours, carries over all pieces that are already here (`Packer::growing` cuts them by a hash of the names, so a new part changes only its own piece), and keeps the old pack on any failure.
- The window follows only when `App.collection` is set, which `desk.rs` does: tests and `shot` never use the network. Taking the collection out of the list of packs switches the preference off as well.
- Trap: the shelf may be open while new parts come. `Shelves::renew` keeps the old one until the new one is read.

## Symbols by hand (`crates/draft`, `ecad parts edit`, window `draw_part.rs`)
- `SymbolDraft` changes the parsed file itself, each step can be undone, and a step of several parts is done whole or
  not at all (`together`). Places are in nanometres with y down, the files have y up.
- Checked with more than 1,000 symbols of KiCad: moved and undone, the file is the same as before.
- Pins stay on the grid of 1.27 mm, as wires can't meet them elsewhere; shapes go by a fifth of it.
- What was typed is taken **before** the click that ends it does anything (start of `show_desk`). Otherwise the
  name goes to the pin that is chosen next, a silent wrong pin.
- The symbol of a chosen part is the page's copy, or the own library's newer one. Saved, all parts with the same
  symbol get it by `Edit::exchange_symbol`, which refuses when a pin moved.
- The same number twice is no mistake if both pins are in different units and have one name (74LS78).
- `(pin_names (offset 0))` means: names over the pins, numbers below them.
- Not there yet: second way to draw a gate (De Morgan), units added or taken away, more names for one pin.

## Footprints by hand (`crates/draft/src/footprint.rs`, `ecad parts pads`, window `draw_footprint.rs`)
- `FootprintDraft` changes the parsed file, as `SymbolDraft` does. y goes down, as in the file. Files from before
  KiCad 8 are converted first, through a blank board and `Board::as_library`.
- `Picture` puts the footprint on a blank board. Everything that is seen, clicked and checked comes from there, so
  that it can't differ from a real board. The window draws it with `Part::Sample`; `Ui::picture_at` says which quads lie
  below it, and the others lie on it.
- What is dragged is tried (`FootprintDraft::trial`) and taken back in each frame, without losing what could be redone.
- Checked with all 15,476 built-in footprints (`cargo test -p ecad-draft --test footprint -- --ignored`, 28 s): each is
  read, written again the same, and the same after it was moved there and back. None has a mistake by our words, 448
  have something to look at: 238 have no pads, 19 a gap in the courtyard, 12 none, about 47 openings in the mask that
  meet, and 27 pads that touch on purpose, such as A9 and B4 of USB-C. So touching pads are never "wrong".
- KiCad 11 reads what we write (`fp upgrade`), with the same number of pads.
- The board's copy is opened if its pads differ from the library's. Its names (`U5`) are put back to `REF**` first.
- Saved, `App::give_footprint` exchanges it in both halves of the design. Locked parts keep the old one and are named.
- Escape never closes a changed footprint, also if it is pressed often.
- Not there yet: pads of different size on each layer, chamfered corners, a picture of the datasheet below it, slanted
  pads (kept, not drawn new).

## Buying (`crates/shops`, `ecad parts buy`, window `buy.rs`)

The app comes without any price. It gets them in two ways, both started by the user:

- **A file from a shop** (`table.rs`): our list is uploaded in the user's browser, the answer is read. Columns are
  known by words. The names of the columns are from knowledge of the shops, **not tried with real exported
  files**: when one is not read, add its words there and a test.
- **The user's own free key** (`ask.rs`): Farnell/Newark/element14 and TME. Only order numbers leave the computer,
  only on a press or `--ask`. The addresses and answers follow the documentation; **never tried with a real
  account**, as we have none.

The terms, read on 2026-12-28. Read them again before you add a shop:

| Shop | May we ask it? |
| --- | --- |
| Farnell, Newark, element14 | Yes, with the user's key. Answers may be kept 48 hours (we: 24), the source must be named |
| TME | Yes, a free licence for programs with the user's token. The words `tme::CREDIT` must stand beside the prices |
| DigiKey | No: not together with other programs' data, no database of one's own |
| Mouser | No: nothing may be stored or shown beside others |
| LCSC | Keys only after a review, terms unclear |
| Nexar (Octopart) | 100 parts in a lifetime for free: useless |

Keys, prices and what is at home lie in the folder of the own parts under `shops`, readable by the user only.

`library/src/passive.rs` and `passive/capacitor.rs` give plain resistors and capacitors a number of Yageo, by the
rule and the ranges in its data sheets (X7R V.25 of 2024, X5R V.21 of 2016, NP0 V.18 of 2019). A capacitor without
a voltage gets the highest up to 50 V. The rule does not say that a shop has the part.
Parts without pins and without a number (logos, holes) are not on the list.

## Replacement parts (`crates/instead`, `ecad parts instead`, window `stand_in.rs`)
- `Shelf::find` compares each pin by number and meaning, the package by its name, the function and figures by the
  words of the library's description, and `facts.txt` where both parts are in it. About 1 s for the first search
  (all libraries are read), then 0.1 s. Nothing goes out to a network.
- A wrong stand-in is worse than none: an unknown voltage or memory size finds nothing (`Unknown::NoFigure`), and what is
  less is always a `Note::Less`. What no description tells (gate voltage, capacitors of a regulator) is named by
  `Original::to_compare`.
- `put` keeps the drawing of the symbol if a pin would move, as wires end there, and deletes the old order numbers.
- Order numbers are cut to the library's name only if what follows has no digits: digits can be a voltage.
- Not compared yet: gain of optocouplers, speed grades, temperature range. Not in the search: resistors, capacitors,
  connectors ("any of the same value and size").
- Try one: `cargo run -p ecad-instead --example try 2N7002`.
