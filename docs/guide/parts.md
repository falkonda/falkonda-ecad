# Parts

KiCad's whole library is built in: 22,946 symbols, 15,476 footprints and 7,255 3D models, and 2,986 parts of our
own. Press `A` and search for a name, a value or what it does. A plain word is
enough: "button", "usb c" or "terminal block" shows the part that most people take first. The same as a command:

```text
$ ecad parts find BME280
Sensor:BME280	3-in-1 sensor, humidity, pressure, temperature, I2C and SPI interface, 1.71-3.6V, LGA-8
```

## A part that is missing

- **From its data sheet:** *Schematic → Make a part from its datasheet* reads the pins and the size from the PDF
  and makes the symbol, the footprint and a 3D body. As a command: `ecad parts read SHEET.pdf`.
- **From an order number:** `ecad parts get TPS54331DR` opens the page with its data sheet in your browser. Save
  the PDF, and the part is made.
- **From a part site:** *Schematic → Add downloaded parts*, or `ecad parts add FILE.zip`. It also takes libraries
  of KiCad, Altium, Eagle and EasyEDA.

Compare a new part with its data sheet before you order. `ecad parts read SHEET.pdf --look` lists what to look at.

## Draw or change a symbol

Select a part in the schematic and press *Change its symbol*, or choose *Schematic → Draw or change a symbol* to
start with an empty box.

- **Add a pin:** choose *Pin* and click an edge of the box, then type its name. What it does (input, supply, ground)
  follows from the name, and you can change it on the right.
- **Move:** drag pins and shapes, or use the arrow keys. `R` turns, `Delete` removes, `Ctrl+Z` brings back.
- **Several at once:** drag a frame around them, or hold Shift while you click.
- *Arrange the pins for me* puts supplies at the top, grounds at the bottom, inputs left and outputs right.

Two pins can't have the same number, and what would not work is said in red below the drawing. The symbol is saved as
a part of your own. All parts in the schematic that had the old one get it, unless pins moved: then their wires would
end in the open, so they keep the old symbol, and Falkonda tells you which.

```text
$ ecad parts edit AP2112K-3.3 --pin 3 --name ON --add-pin --name SENSE --kind input
```

## Draw or change a footprint

Select a part on the board and press *Change its pads*, or choose *Schematic → Draw or change a footprint* to
start with an empty one. If your part comes in a usual package, *Make a part from its datasheet* is
faster.

- **Move and change:** drag a pad, or type its place, size, hole and form on the right. What you type goes to all
  pads that you selected. A single line has points at its ends to drag.
- **Rows:** draw one pad, select it, say how many copies and how far apart, and press *Copy, and count on*.
- **Numbers:** *As a chip* counts down the left side and up the right one, *Row by row* also takes `A1`. *As chosen*
  follows the order in which you selected the pads.
- **Pads of any form:** draw a *Shape* on *Copper* over a pad, select both and press *Join with the pad*.
- *Draw the free room for me* draws the line inside which no other part may stand.

Pads that would touch or a hole that eats its pad are said in red. Saved, the footprint is a part of your own, and all
parts on the board that had the old one get it, in the schematic too. Locked parts keep the old one.

```text
$ ecad parts pads Package_SO:SOIC-8_3.9x4.9mm_P1.27mm --pad all --size 2.2 0.6 --rename SOIC-8-Hand
$ ecad parts pads Sensor --new --add-pad --size 1.5 0.6 --at -2.7 -1.9 --copies 3 0 1.27 --room
```

## Buy the parts

*Make → Parts to buy* lists every part with what it costs and who has it, for as many boards as you like.

1. **Order numbers.** A shop needs the number of the maker, such as `RC0603FR-0710KL`. *Fill in order numbers*
   gives one to all plain resistors and capacitors. For other parts, the buttons beside *Look at* search the
   shops; copy the number into *Order number*. All of them go into your schematic.
2. **Prices**, in one of two ways:
   - *Save the list*, upload it at DigiKey, Mouser, LCSC or any other shop, and drop the file that you get there on
     the window. No account is needed in Falkonda.
   - *Connect a shop*: Farnell (with Newark and element14) and TME answer with a free key of your own. Then *Ask
     the shops* is enough. Only order numbers are sent, and only when you press it. The key stays on your computer.
3. **At home**: say how many you have, and only the rest is bought.

Falkonda takes the cheapest offer that has enough in stock. Click another one to take that, or choose *All from*
one shop to pay shipping once. Everything works without a network, with the prices that came last.

```text
$ ecad parts buy board.kicad_sch --boards 5 --fill --list order.csv
$ ecad parts buy board.kicad_sch --boards 5 --prices from-the-shop.xlsx
```

Prices change, and what fits on paper may be sold out: look at the cart before you pay.

## Another part in its place

Is a part sold out or too dear? Select it and press *Other parts that fit*, or choose *What else fits* beside it in
*Parts to buy*. Falkonda looks for parts with the same pins, the same size and the same function, the best first, and
says in yellow what is worse: `800 mA instead of 1 A`. *Take* puts one into your schematic. Undo brings the old one
back.

Falkonda compares what the library says. It can't see everything, so it also names what to compare in the data
sheets before you order.

```text
$ ecad parts instead AMS1117-3.3
$ ecad parts instead board.kicad_sch U1 --take NCP1117-3.3_SOT223
```

## Parts from everyone

There is a [public collection](https://github.com/falkonda/parts) that grows bit by bit. Falkonda looks once a day
whether it has new parts, and shows them in the same search as all others. A part is loaded when you take it, and
stays on your computer, so it also works without internet. Nothing about you or your project is sent. As with every
download, GitHub sees which file was asked for. *Preferences → Projects* switches it off.

**Give yours to everyone:** *Schematic → Give a part to everyone*. Say who makes it, where its data sheet is and what
it is. Falkonda looks for mistakes, such as a pin without a pad. **Give it** puts a small file among your downloads and
opens a page: drop the file there and press the button. You need a free account at GitHub, but no Git. A program checks
the part again, then a person looks at it.

Compare each pin with the data sheet before: no program can see that two names were swapped. Give only what you drew
yourself or made with Falkonda, since files of part sites and makers may not be handed on.

```text
$ ecad parts give XY1234 --maker "Example Semiconductor"
$ ecad parts follow
```

## Share your own

*Schematic → Your parts and packs* loads packs of others and makes one of yours. Your projects keep a copy of the
parts they use, so they open anywhere, also in KiCad.
