# Your first board

## In the window

The start screen has two courses. Each goes from an empty page to files that you can order, one step at a time.
Falkonda sees when a step is done and shows the next one.

- **Light an LED**, about 15 minutes: a connector, a resistor and a lamp.
- **A lamp that blinks**, about 45 minutes: a timer chip, and a capacitor that fills and empties.

The row at the top shows the way of every board: **Schematic, Place, Route, Check, Simulate, Make**. A tick
means that this step is done. Click a step to see all it can do, in plain words.

Four things to remember:

- `Ctrl K` searches for any part, net or command.
- `?` tells you what is under the pointer, and why it is there.
- `Ctrl Z` takes back anything, also a whole new layout.
- Saved, and it was better before? *More → Go back to an earlier version* shows what each save replaced, with
  pictures. Click one to have it back. What you have now is not lost either.

## The same with commands

This makes a blinking lamp in about ten seconds. It needs the [source code](install.md#build-it-yourself), as the
example is part of it.

```sh
ecad new work/blink
ecad script work/blink/blink.kicad_sch examples/blinker.kern
ecad make work/blink/blink.kicad_sch
```

The first line makes an empty project, the second draws the schematic, the third places, routes and checks the
board and writes the files for the factory. Now switch it on:

```sh
ecad simulate work/blink/blink.kicad_pcb
ecad live work/blink/blink.kicad_pcb --watch OUT --table blink.csv wait 3
```

`OUT` goes up and down about once a second: the lamp blinks. To look at the board, open
`work/blink/blink.kicad_pro` in Falkonda or KiCad.
