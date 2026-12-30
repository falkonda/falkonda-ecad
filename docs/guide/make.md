# Files for the factory

You order two things: the empty board from a board house, and the parts, or the board with its parts already on it.
Falkonda makes the files for both.

## Make the files

1. Press `Ctrl M`, or click **Make** at the top and then **Make the files for the board house**.
2. Falkonda looks at the board first. If something is open or wrong, it says so and shows you where. Repair it, then
   come back.
3. Click **Make the files**, then **Show the folder**.

## Who can make it

The page lists some factories under **Who can make it**. Falkonda measures the copper and the holes of your board and
compares them with what each factory says on its own page:

| It says | That means |
| --- | --- |
| can make it | everything is within its limits, without extra cost for small sizes |
| costs more | it makes it, but something on your board makes it dearer |
| outside its limits | something is finer or larger than its page allows. Ask before you order there |
| not known | its page says nothing about boards with so many layers |

1. Click a factory to see the reasons, each with the size that would cost nothing extra.
2. Click **Show** beside a reason to see the places on the board.
3. To keep to a factory from the start, take its limits as [rules of your board](routing-rules.md). Then the check and
   the autorouter hold them too.

The limits were read on the day that stands below the list, and factories change them. Look at the factory's page
before you order.

As a command: `ecad factory board.kicad_pcb`, or `ecad factory board.kicad_pcb JLCPCB` for one of them.

## Several boards on one sheet

Small boards are often made as a **panel**: many of them on one sheet, which is broken apart at the end. Machines that
put parts on need this for boards that are too small to hold.

1. Click **Make** at the top, then **Several boards on one sheet**.
2. Falkonda chooses how many boards fit well and what holds them together, shows the sheet, and says why. Change the
   numbers with **−** and **+**. **Choose the best again** goes back.
3. **Grooves** (V-cut) are straight lines along which the sheet breaks. They need a rectangular board with nothing close
   to its edge. **Bridges** are small pieces with a row of holes, for any other shape.
4. Keep **Strips for the machine that puts parts on** if a factory places the parts. They have three marks for its camera
   and four holes to hold the sheet.
5. Click **Make the files**. They are in the folder `fabrication-panel` beside your board, apart from those of the
   single board. Send only one of the two.

When you order, say that you bring the panel yourself, and that there is one design in it. In the lists of parts, `3-R7` is
R7 on the third board. What is printed on the boards stays `R7`.

As a command: `ecad panel board.kicad_pcb fabrication-panel`. With `--across 3 --down 2`, `--score` or `--tabs`, and
`--no-rails` you choose yourself.

## The files

They are in the folder `fabrication` beside your board:

| File | What it is for |
| --- | --- |
| `…-gerber.zip` | the board itself: copper, holes, print. The board house needs only this one |
| `…-parts.csv` | the parts list: what to buy, and how many |
| `…-all-pos.csv` | where each part sits, for a factory that puts them on |
| `…-drawing.pdf` | sizes, layers, holes and notes on one page, and where each part goes on the next |
| `…-ipc2581.zip` | the whole board with its parts in one file. Send it instead of the others if a factory asks for IPC-2581 |
| `…-odb.tgz` | the same, for a factory that asks for ODB++ |
| `…-drill-map.pdf` | all holes on paper |
| `….d356` | test points: which places have to be connected |

As a command: `ecad fab board.kicad_pcb fabrication`.

## The drawing

Open `…-drawing.pdf` before you order. It is made by itself from your board:

- **Page 1, for the board house:** the outline with its size, where the mounting holes are, what each layer is made of,
  how many holes of each size, and notes on what is special about the board.
- **The pages after it, for assembly:** each part in its place with its name, one page for each side. A dot marks pin 1,
  a bar the first pad of diodes and capacitors that must not be turned round. Parts that are not fitted are
  crossed out.

Name, company, revision and date come from the title block of the board.

As a command: `ecad drawing board.kicad_pcb board.pdf`.

## One file for everything

Large factories often ask for IPC-2581 or ODB++: one file with the copper, the holes, what each layer is made
of, all nets and all parts, so nothing has to be put together from many files. Falkonda makes both together with the
others, as `…-ipc2581.zip` and `…-odb.tgz`. Send one of them, or the files above, but never two kinds, so that nobody
has to ask which one counts. If the factory takes either, choose IPC-2581, which belongs to no company.

As commands: `ecad ipc2581 board.kicad_pcb board.xml` and `ecad odb board.kicad_pcb board.tgz`.

## Before you order

1. Run the check (`F7`) until nothing is left that you cannot explain.
2. Look at the board in 3D (`Alt 3`). Do the connectors point outwards? Does it fit its case?
3. Compare the footprints of the main chips with their data sheets.
4. Compare the order numbers in the parts list with what you mean to buy. The list goes by the board: after a
   change in the schematic press `F8` to bring it over. The program tells you if you forget.
5. Print the board in its true size (`Ctrl P`) and lay the real parts on the paper.

## Order it

1. Open the website of a board house and upload the file that ends in `-gerber.zip`.
2. Look at its preview: is the outline right, are all holes there, is the print readable?
3. Compare the size and the number of layers with what Falkonda shows on the right when nothing is selected.
4. Leave the rest as it is offered for a first board: 1.6 mm thick, any colour. If your layers show another thickness,
   choose that one.
5. For a board with its parts on it, also upload the parts list and the positions. Look at each part in the preview:
   factories count turns differently, so chips, diodes and plugs may have to be turned there.

Order few of a new board. The first one nearly always teaches something.

## For the case

Whoever draws the case needs the board as a body, with everything that stands on it.

1. Open the board, click **Make** at the top and then **Save it as a STEP file**.
2. The file lies next to your board and has its name. Falkonda names the parts whose height it had to guess: look
   those up in their data sheets before you make a lid that is only just high enough.
3. Open it in SolidWorks, Fusion, FreeCAD or any other mechanical program. Each part has its name from the board,
   such as `U1`, and can be hidden by itself.

Zero is the middle of the board, half way through it, or the drill and place origin if the board has one. After a
change, do it again: Falkonda writes over its own file, and never over one from another program.

As a command: `ecad step board.kicad_pcb board.step`. `--no-parts` gives the bare board, `--vias` also the holes of vias.

## Write sizes on the board

`Shift S` measures and leaves the size on the board, with arrows:

- Click two places, then where the line goes. Above or below them it says how far they are apart sideways, beside them
  how far up and down, and otherwise the straight way.
- Click a circle or a hole for its radius.
- `Enter` writes the size of the whole board, and where its screw holes are.

**Write a note with an arrow** (under **Make**) points at a place and says something about it. Both go on the layer for
drawings, which is not printed. Another layer, the units and the digits are at the right when you select one, and KiCad
can change them too. As a command: `ecad measure my-board.kicad_pcb`.

Sizes follow the board. When you drag a part, the sizes that begin or end on it go along and show the new number while
you drag, so you can put a plug exactly 12 mm from the edge. Give the board another shape, and its sizes say the new
ones. The commands `ecad move`, `line-up`, `place` and `shape` take them along too.

## Print

`Ctrl P` prints, or makes a PDF. As a command: `ecad print my-board.kicad_sch out.pdf`. Boards are printed in their
true size.
