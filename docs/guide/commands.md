# Commands and scripts

Everything the window does is also a command. `ecad help` lists all of them. The most useful:

| Command | What it does |
| --- | --- |
| `ecad new FOLDER/NAME` | a new project |
| `ecad make SCHEMATIC` | the whole way: placed, routed, checked, factory files |
| `ecad layouts SCHEMATIC` | several finished boards to choose from |
| `ecad arrange BOARD` | place the parts |
| `ecad judge BOARD` | points for the places of the parts, and what could be better |
| `ecad rules BOARD` | widths, gaps, vias, net classes, and who can make them |
| `ecad route BOARD` | lay the missing tracks |
| `ecad along BOARD U1 20,8 40,8 J1` | lay all tracks between two parts along a rough line |
| `ecad vias BOARD beside NET` | a wall of vias beside tracks; also at the `edge`, `along` a line or all over an area (`in`) |
| `ecad keep-out BOARD X,Y X,Y` | an area without tracks, vias and copper; without places it lists those there are |
| `ecad measure BOARD` | writes the sizes of the board on it, or how far any two places are apart |
| `ecad erc SCHEMATIC`, `ecad drc BOARD` | check; `--json` for programs |
| `ecad repair BOARD` | repair what tracks and vias can repair |
| `ecad upgrade` | gets the newest Falkonda; `--look` only says what is new, `--back` goes back to the version before |
| `ecad earlier FILE` | what a board or schematic was before each save; `--back 1` goes back to the newest of them |
| `ecad why BOARD [PLACE]` | why things are as they are |
| `ecad simulate BOARD` | volts, amps and heat |
| `ecad simulate SCHEMATIC` | what a circuit does: at rest, over time, at each frequency, with other values or tolerances |
| `ecad impedance BOARD` | how quiet the supply of each chip is at each frequency, and which capacitor is missing |
| `ecad first BOARD` | where to measure on the real board, and what is broken |
| `ecad live BOARD STEP...` | run the board |
| `ecad draw FILE PICTURE.png` | a picture of a board or a page |
| `ecad factory BOARD` | who can make the board, where it is too fine, and what makes it dearer |
| `ecad product FILE` | several boards that are one product: how they are joined, and what is wrong between them |
| `ecad panel BOARD FOLDER` | several boards on one sheet, with all files for the factory |
| `ecad pins BOARD` | better pins for the processor, so that tracks get short, and a file with them for the program |
| `ecad line-up BOARD left R1 R2` | brings parts to one line, or spreads them evenly, with their tracks. Works for schematics too |
| `ecad repeat BOARD U1` | lays all equal circuits out like the finished one that `U1` is in, with their tracks |
| `ecad replace SCHEMATIC SDA SCL` | find and replace on all sheets, or in the texts of a board |
| `ecad table SCHEMATIC parts.csv` | all parts with their fields for a spreadsheet; `--from parts.csv --write` takes the changes back |
| `ecad diff BOARD` | what has changed since the last commit or save, or between two files, in words |
| `ecad merge BEFORE MINE THEIRS` | puts the work of two people into one file; `ecad merge --git` teaches git to do it |
| `ecad fab BOARD FOLDER` | files for the factory |
| `ecad parts buy SCHEMATIC` | what the parts cost and who has them, and a list to order by |
| `ecad parts instead SCHEMATIC U1` | other parts that fit in its place, and what is worse about them |
| `ecad parts edit NAME` | shows the pins of a symbol, adds, changes, swaps and arranges them |
| `ecad parts pads NAME` | shows the pads of a footprint, changes, adds, copies and counts them, and draws lines and texts |
| `ecad parts give NAME --maker WHO` | checks a part of yours and packs it for everyone |
| `ecad notices` | whose work is in Falkonda, and the licences |

Many commands take `--try`, which changes nothing and only tells you what would happen.

## Scripts

Scripts are written in [PartScript](https://github.com/falkonda/PartScript). They draw schematics and change boards.
[blinker.kern](https://github.com/falkonda/falkonda-ecad/blob/main/examples/blinker.kern) draws a whole circuit.

```sh
ecad script my-board.kicad_sch my-script.kern --try
```

In the window, `F9` opens the page for scripts. The full guides:
[boards](https://github.com/falkonda/falkonda-ecad/blob/main/crates/script/GUIDE.md) and [schematics](https://github.com/falkonda/falkonda-ecad/blob/main/crates/script/SHEET_GUIDE.md).

## With a language model

Falkonda needs none. If you want one to help, there are three ways:

- It works on the design that is open in the window, and you watch: [Work with an AI](work-with-an-ai.md). AI programs start
  `ecad serve` for that.
- `ecad serve FILE` is a server (MCP) through which it works on a saved board or schematic without a window. If the file is
  open in a window that lets an AI in, it works there instead, so that nothing is written over.
- With a skill it uses the commands on this page by itself. `ecad skill --install` once, and Claude Code, Codex, Gemini CLI and Cursor on
  this computer know how. Start them again, then write what you want, such as "Make me a night light with a coin cell". For any other AI,
  give it what `ecad skill` prints. `ecad skill --remove` takes it away again.

Look through what it makes, as you would with your own work.
