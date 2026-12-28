# Your first board

## In the window

Falkonda leads you from an empty page to files that you can order, one step at a time.

1. Click **Build your first board** on the first page. In the program for circuit boards alone, it stands there
   already.
2. Click **Light an LED**. It takes about 15 minutes: a connector, a resistor and a lamp.
3. Do what the box at the bottom says, or click its black button. **Why?** explains the step.
4. Falkonda sees when a step is done, ticks it in the list on the right and shows the next one. `F1` hides the box
   and brings it back.

Then try the second one, *A lamp that blinks*. It takes about 45 minutes: a timer chip, and a capacitor that fills and
empties.

## A board of your own

1. Click **New circuit board** on the first page (**New board** in the program for circuit boards alone), give it a
   name and click **Begin**.
2. Draw the circuit: press `A` to search for a part, `W` to join two pins. [Schematics](schematics.md) shows the rest.
3. Press `Shift F8`. Falkonda chooses the footprints and layers, places the parts and lays the tracks.
4. Press `F7` to look for mistakes, and `F11` to switch the board on before you build it.
5. Press `Ctrl M` for the files, and [order it](make.md).

The row at the top shows the way of every board: **Schematic, Place, Route, Check, Simulate, Make**. A tick
means that this step is done. Click a step to see all it can do, in plain words.

The boards you worked on wait on the first page of the window. Click one to go on. The cross in its corner takes it off
that page, and its files stay.

Four things to remember:

- `Ctrl K` searches for any part, net or command.
- `?` tells you what is under the pointer, and why it is there.
- `Ctrl Z` takes back anything, also a whole new layout.
- Saved, and it was better before? *More → Go back to an earlier version* shows what each save replaced, with
  pictures. Click one to have it back. What you have now is not lost either.

## The same with commands

This makes a blinking lamp in about ten seconds. It needs the [source code](https://github.com/falkonda/falkonda-ecad/blob/main/docs/guide/install.md#build-it-yourself), as the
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

The line of `OUT` ends with `0.99 Hz`: it goes up and down about once a second, so the lamp blinks. The list of
lights below shows only the last moment. To look at the board, open `work/blink/blink.kicad_pro` in Falkonda or KiCad.
