# Files for the factory

You order two things: the empty board from a board house, and the parts, or the board with its parts already on it.
Falkonda makes the files for both.

## Make the files

1. Press `Ctrl M`, or click **Make** at the top and then **Make the files for the board house**.
2. Falkonda looks at the board first. If something is open or wrong, it says so and shows you where. Repair it, then
   come back.
3. Click **Make the files**, then **Show the folder**.

They are in the folder `fabrication` beside your board:

| File | What it is for |
| --- | --- |
| `…-gerber.zip` | the board itself: copper, holes, print. The board house needs only this one |
| `…-parts.csv` | the parts list: what to buy, and how many |
| `…-all-pos.csv` | where each part sits, for a factory that puts them on |
| `…-drill-map.pdf` | all holes on paper |
| `….d356` | test points: which places have to be connected |

As a command: `ecad fab board.kicad_pcb fabrication`.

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

## Print

`Ctrl P` prints, or makes a PDF. As a command: `ecad print my-board.kicad_sch out.pdf`. Boards are printed in their
true size.
