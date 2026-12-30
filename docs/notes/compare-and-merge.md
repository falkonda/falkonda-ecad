# Compare two versions, and merge them

State: 30 December 2026.

**Comparing** (`crates/diff`, `crates/app/src/differs.rs`, `ecad diff`)
- Things are matched by their ids and then by their names, never by their place in the file. What only looks different has
  `only_looks` and is left out unless asked for.
- States come from files, the kept versions (`ecad-earlier`) and git (`State::of_git`, which runs `git show`).
- The window compares again after each change, in the background. `Differs::old` goes along with that work and comes back with
  the answer. If the work ends without one, the panel says that this program has a fault.
- Two parts of the picture (`Part::Gone`, `Part::New`) lie over the dimmed design. `Part::Fresh` is something else: what an AI just changed.

**Merging** (`crates/merge`, `ecad merge`, "Put both together")
- By the tree of the file: a part, track or value is known by its id or name. What one side changed is taken over. Where both
  changed the same, one wins and that is told (`Clash`). A name given twice by two people is told (`twice`).
- The window looks for the state that both started from: the kept one or commit of which theirs has changed the least.
- `ecad merge --git` writes `.gitattributes` and a merge driver into the settings of that copy. Git does not take drivers from the
  repository itself, so each person runs it once.
- Schematics: pages are matched by their place beside the first one (`by_place`).

**Checked** by the tests of both crates, `crates/app/tests/app/differs.rs`, a real git merge, and vme-wren merged with itself changed on two
sides (17 s).

**Not done:** differences in 3D; undo of a merged schematic in the window (yours alone is among the earlier versions); footprints and symbols in libraries are merged but not compared.
