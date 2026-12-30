<!-- 0.2.0 -->
Falkonda for circuit boards has learned a lot since 0.1.1. The main app is now [Falkonda](https://github.com/falkonda/falkonda/releases/latest), with circuit boards and 3D parts in one window. This one stays for those who want circuit boards alone.

**New**

- **New versions come by themselves.** Falkonda fetches them while you work and asks before it restarts. You can go back, or switch it off.
- **Earlier versions of your designs:** what a save replaces is kept, and comes back with one click.
- **Points out of 10 for each layout,** with what keeps it from 10.
- **Smaller boards with parts on both sides** are offered beside the usual ones.
- **Rules of a board set by hand:** widths, gaps, vias and net classes, with the limits of four factories.
- **Power connected, unused pins marked** and what a chip needs drawn, in one click each.
- **Parts to buy:** what a design costs and who has the parts, from a shop's price list or with your own key for Farnell and TME.
- **Simulation** tells which parts are beyond their limits, and how far each voltage can be off.

**Better**

- **Placing:** parts stand closer to where an engineer puts them, with room for the vias of dense chips.
- **Routing:** wide supplies, memory lines from chip to chip, more connections made on very large boards.
- **The window:** plain words for mistakes, courses that show the next pin, and everything within reach of the keyboard.
- **Before the files are made** Falkonda tells mistakes of the schematic, and values that the board does not have yet.

**Install it**

- **Windows** (64-bit, 10 or 11): open `Falkonda-Setup.exe`. Windows may say that it protected your PC, because we don't have a signature yet: click *More info*, then *Run anyway*.
- **Linux** (64-bit, from 2018 or newer): unpack `ecad-linux.tar.xz` and double-click **Install Falkonda**.
- **Without a window,** for servers: `ecad-headless-linux.tar.xz` and `ecad-headless-windows.zip` hold the command `ecad` alone.

Version 0.1.1 and older can't fetch this one: install it over the old one once. Your designs and settings stay.

**Good to know**

- Falkonda is young. Keep a copy of designs that matter, and look through every board before you order it. A board with mains voltage must be checked by someone qualified.
- Windows was hardly tried on real PCs so far, and macOS never: [tell us](https://github.com/falkonda/falkonda-ecad/issues/new/choose) how it goes.
