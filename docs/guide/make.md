# Files for the factory

**Make the files for the board house** (`Ctrl M`) writes one folder with Gerbers, drill files, part positions, the
parts list and test points. If something is open or wrong, it tells you first.

```sh
ecad fab board.kicad_pcb fabrication
```

## Before you order

1. Run the check (`F7`) until nothing is left that you cannot explain.
2. Look at the board in 3D (`Alt 3`). Do the connectors point outwards? Does it fit its case?
3. Compare the footprints of the main chips with their data sheets.
4. Compare the order numbers in the parts list with what you mean to buy. The list goes by the board: after a
   change in the schematic press `F8` to bring it over. The program tells you if you forget.
5. Look at the files once more in the preview of your board house.

## Print

`Ctrl P` prints, or makes a PDF. As a command: `ecad print my-board.kicad_sch out.pdf`. Boards are printed in their
true size, so you can lay the real parts on the paper.
