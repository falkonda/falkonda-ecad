# Schematic parts

- Libraries: `ecad_library::Libraries::for_project(folder)` reads both tables; `.footprint("Lib:Name")`, `.symbol("Lib:Name")`; `Library::read_symbols()` for choosers.
- Placing (crate schematic): `Edit::add_symbol(&symbol.doc, &symbol.id, at, unit)`, or `ecad place SCHEMATIC LIB:NAME X Y`. KiCad's ERC finds no difference to the libraries.
- Fields (crate scene, inside `Design::edit_all`): `place_fields(all, page, &nodes, avoid)` after placing, `keep_fields_beside` after turning. Same as KiCad 11 on 9,881 of 9,892 symbols.
- Numbering (crate schematic, inside `edit_all`): `all.number(&parts, Renumber::New | All | AllAndRegroup | Copies, &rules)`, `all.number_symbols(page, &nodes, which)` for new or pasted symbols, `Design::numbers` to preview; rules are in `Project::numbers`. Command: `ecad number SCHEMATIC`. Same as KiCad 11 on 230 projects, except for copies where KiCad itself gives one unit twice.
- Not done in numbering: suffixes for reused sheets (new in KiCad 11, off by default), writing `used_designators` back to the project.
- Parts of a schematic: `Design::components`. Board from schematic: `ecad_update::{links, preview, apply}`, or `ecad update SCHEMATIC BOARD`. Checked with KiCad's `pcb drc --schematic-parity` on 18 demo projects.
- Symbols that were deleted: `Options::follow` (on, unlike KiCad: `Options::of_kicad`, `--as-kicad`) takes their footprints off the board, and a new symbol of the same name gets the old footprint with place and tracks. It is off if a sheet could not be read (`Options::for_design`), since nothing was deleted then. The guide tells such parts as "The board is behind the schematic". On 24 KiCad demos it changes nothing.
- Supplies: `power(name)` in a script takes the library's own symbol if there is one, else its VCC, or GND for names with GND or VSS in them, and only changes the value. A changed symbol in the page would make KiCad's ERC say "does not match the copy in the library" for each.
- KiCad's own answers for fields and numbers came from a private build of its `eeschema_jobs_handler.cpp` that prints them; env `ECAD_FIELDS`, `ECAD_NUMBERS` name the folders with them for the tests.
