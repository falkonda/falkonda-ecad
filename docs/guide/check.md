# Check and repair

**Look for mistakes** (`F7`) checks distances, holes, connections, and whether the board still fits its schematic.
Each finding is shown on the board. Where Falkonda knows a repair, it draws it first; the board changes only when
you press **Repair**. A repair is offered only after all checks ran again and nothing new was wrong.

```sh
ecad drc board.kicad_pcb           # find mistakes
ecad repair board.kicad_pcb --try  # tell what could be repaired
ecad repair board.kicad_pcb        # do it
```

## Fast signals and radio noise

*Check → Signals and radio noise* (`Shift F7`) says whether clocks ring, whether fast data arrives, and how loud the
board is next to the limits of FCC and CE. **This is an estimate, never a pass.** Only a test house can say that.

```sh
ecad advice board.kicad_pcb   # tips about signals, power and noise
ecad eye board.kicad_pcb      # what the receivers of fast signals see
ecad noise board.kicad_pcb    # what a test house would hear
```

## Mains voltage

Falkonda keeps wide gaps around the mains and tells you what is missing. It never says that a board is safe. Have
someone qualified look at it before you build it.
