# Place and route

**Place and route in one go** (`Shift F8`) makes the whole board: the number of layers, the place of each part, the
tracks and the copper areas. Nothing has to be set. Or take the two steps one by one:

- **Place all parts** (`Shift M`) moves parts and lays no tracks.
- **Route all connections** (`Shift W`) lays tracks and moves no part.

With a command, from the schematic to factory files:

```sh
ecad make my-board.kicad_sch
```

## Choose from several boards

![Finished boards at the same scale, from the coolest to the smallest, and what the smallest one costs more](../pictures/pick-a-board.webp)

**Changed the schematic afterwards?** `F8` brings it over: new parts and values, other wires. A part that you deleted
leaves the board too. If you draw it again, it gets its old place and tracks back.

**Smaller, cheaper or cooler boards** (`Alt F8`) makes several and shows them at the same scale. Beside each stands
what it gains and what it costs. You say what may be given up for a smaller one, such as parts that are easy to
solder by hand. As a command: `ecad layouts my-board.kicad_sch`.

**Yours or a new one?** Your board stays until you pick another. When the search is *Finished*, one line says what the
best new one has over yours, such as *8 % smaller, but 3 more vias*, or that yours is still the best.

**Parts on both sides?** If small parts on the back make a new board clearly smaller, *Choose a layout* shows such a
board too, with how many parts go there and what soldering both sides costs more. Plugs, buttons, lamps and large parts
stay on top. *Top only* hides it.

## A module on two rows of pins

An ESP32 board, a Pico or a Nano often sits on two headers. Falkonda sees that from their names, such as `U1A` and
`U1B`, or from the nets at their pins. It puts them as far apart as the module needs, keeps plugs, buttons and tall
parts out from under it, and makes it one of the mistakes if a module does not fit.

Boards called only "ESP32" are sold in several widths. Then the list of mistakes (`F7`) says *Size of a module is a
guess* and draws a line where to measure. Measure your module from the middle of one row of pins to that of the other:

- **It is right** if the number is the same.
- **Other size** takes yours, such as `22.86 from U1A`. If tracks are there already, it looks for new layouts at once.
- **No module** if the two headers have nothing to do with each other.

As a command, before the board is made: `ecad fix my-board.kicad_sch U1B 25.4 from U1A`.

## Better pins for the processor

Most jobs of a processor can be done by many of its pins. From the right ones, tracks are short and don't cross.

1. Place the parts first, because where they are decides which pins are best.
2. Open **Place** and take **Better pins for the processor**.
3. Look at the lines from the processor to the other parts. **Now** and **With better pins** switch between them.
4. Take the tick away from a net that has to stay. A net below "These stay, unless you say any pin will do" moves too
   if you tick it. That is for nets where the schematic doesn't tell what they need.
5. Click the button at the bottom right. It says how many pins change. The schematic and the board change together. Then lay the tracks (`Shift W`).
6. Click **Write them for the program**. `pins.h` (C, Arduino) and `pins.py` (MicroPython) are then in the folder
   `program-pins` next to the board.

Only what surely works on the other pin moves: I2C goes only where the chip has I2C, a voltage is measured only where it
can be measured, and a lamp that may be dimmed stays on a pin that can do so. Pins for USB, loading the program, the start of the
chip and its crystal stay. Each net that stays says why. The app knows STM32, RP2040, RP2350, ESP32 (also S2, S3, C3 and C6), nRF52832,
nRF52840 and ATmega328.

As a command: `ecad pins my-board.kicad_pcb` shows it, and `--write` does it.

## Use a finished layout again

Many boards have the same circuit several times: four channels, six drivers, two regulators. Finish one of them, and
the others get the same places, tracks, vias, areas and names. You need no rooms and no setup, as Falkonda sees by itself which
circuits are equal.

- **On one board:** select any part of the finished circuit and click **Lay out 3 others like CH1** at the right. `Ctrl Z`
  takes it back.
- **One more channel:** use its sheet again in the schematic (`Ctrl D`) and press `F8`. The new one goes on in the
  row of the others, with its tracks.
- **In the next project:** keep the block with `Shift B`. Its layout goes along, and comes back with the block.
- **On a new board:** each finished circuit gets its place as one piece, and everything else is laid around it.

If something is in the way, or a copy has other parts, the rest is laid out and a line says what is open. A locked main part
keeps its place, and the others go to it.

```text
$ ecad repeat mixer.kicad_pcb IC5
CH4: 26 parts, all connected
CH1: where it stands
CH2: where it stands
CH3: where it stands
```

`ecad repeat mixer.kicad_pcb` alone lists the circuits that are there several times. `--to IC2` changes only that one, and `--try`
changes nothing. `ecad update` and `ecad make` do it by themselves; `--no-layouts` keeps them from it.

## How good is it?

While it searches, it says which try it is ("Try 3 of at most 12") and how long it takes at most. You can take a layout
at any time. When the search is over, it says "Finished".

The first layout is the best one. Others are called by what they are best at, such as "Smallest" or "Short tracks".
Each has points out of 10. They tell how an experienced engineer would see the places of the
parts: capacitors right at their chips, fuses behind their plugs, sockets at the edge, equal parts in rows. Below the layouts stands what keeps the
chosen one from 10. Click a line to see the parts. Your own layout gets points too.

As a command, for any board: `ecad judge board.kicad_pcb`.

## What is printed on it

A new board says what to connect where: + and - at a battery, TX and RX at a header, RESET at a button. The words come
from the names in your schematic, so name the nets at your connectors. `ecad names board.kicad_pcb --fix` adds them to a
board that you have already, and moves names that stand at the wrong part, under another part or far from their own.
The window tells you about these too, with a button that moves them.

Not every part needs its name on the board. Plugs, switches, test points and chips get one. Small resistors and
capacitors get theirs too, but if they stand too close together for that, all small parts on that side go without. The
drawing for assembly has all names in any case. You can decide yourself:

| You want | In the window | As a command |
| --- | --- | --- |
| all names, none, or none of small parts | *Make → Choose the names printed on the board* | `ecad names board.kicad_pcb print all` |
| the name of one part, or not | select it, *Printed name* | `ecad names board.kicad_pcb R5 always` |

`auto` instead of `all` or `always` leaves it to Falkonda again.

## Say what you want

| You want | In the window | As a command |
| --- | --- | --- |
| a shape and size | *Place → Shape and size of the board* (`O`) | `ecad shape board.kicad_pcb "circle 30"` |
| the shape of your case | the same, with its drawing (DXF) | `ecad shape board.kicad_pcb case.dxf` |
| a part at one place | select it, `Shift K` | `ecad fix my-board.kicad_sch J1 left edge` |
| parts that are not too tall | | `ecad heights my-board.kicad_sch front 5` |
| wishes for the tracks | *Route → What I want of the tracks* (`I`) | the options of `ecad route` |
| widths, gaps, vias and net classes | *Route → Rules of this board* (`Shift I`) | `ecad rules board.kicad_pcb` |

If something cannot be kept, the check says so and why.

Widths, gaps, vias and net classes have [a page of their own](routing-rules.md).

## By hand

- `W` lays a track, `Alt W` a pair. Others are pushed aside.
- `Q` lays many at once: hold the mouse button and draw a rough line from one part to another.
  Everything that connects the two gets a track along your line, side by side. `V` on the way goes
  on on the other side. To lay only one, zoom in and start on its pad. If the result is not
  what you meant, change the width or what may be pushed in the panel, and it is laid again.
- `M` moves a part with its tracks.
- `L` makes tracks equally long.
- `X` leads all pads of a chip out.
- `P` draws a copper area, `B` fills all of them again.
- `J` goes to the next open connection.

Drawing a line works as a command, too. The places between the two parts are the line:

```text
$ ecad along my-board.kicad_pcb U1 20,8 40,8 J1
```

On a board with four layers or more, a via can end at the next layer instead of going through the whole board: *To the
next layer* in the panel beside the track. Falkonda takes a laser or a drilled hole, whichever fits. Such boards cost
more. The page with the files for the board house says how often the board has to be pressed for it, and which holes
nobody could make.

The autorouter takes such vias by itself, but only for connections that have no room for one through the whole board, or
for all if a dense board is too full without them. It then says how many there are, for which connections, what the
board house has to do for them and roughly what that costs. **The same with normal vias** lays them all once more
without; `Ctrl Z` goes back to the first. *What I want of the tracks* has the choice: never, at most so
many, only at some parts, or only in an area.

Around the pads and tracks of a supply it lays an area of copper on the outer layers where there is room for one. That
carries more current and stays cooler. It goes away with the tracks, and *Areas of copper for supplies* switches it off.

## Rows of vias

A row of ground vias keeps radio waves where they belong, and joins the ground of all layers. Take **Rows of vias**
(at the left, or under **Route**), then:

- Click a track: it gets vias on both sides, all the way. Both lines of a pair count as one.
- Click along a line and end it with a double click, or pull an area open to fill it.
- `Enter` goes all around the board's edge.

The vias are only shown at first. The panel says how many there are, where there was no room, and up to which
frequency they are a wall. Change how far apart they are and how large, then put them on the board with `Enter`.
They need ground on two layers to join: draw it with `P` first.

```text
$ ecad vias my-board.kicad_pcb beside RF_IN --up-to 5GHz
$ ecad vias my-board.kicad_pcb edge
```

## Keep an area free

`Shift O` draws an area without tracks, vias and copper, such as below an antenna. Pull it open or click its corners.
At the right you choose what it forbids, also pads or whole parts, and on which layers. As a command:
`ecad keep-out my-board.kicad_pcb 100,60 120,80`.

A copper area has the same ticks for its layers, so one area can fill several of them.

## Line up parts

Select two or more parts. At the right, below their number, is a row of buttons. The first six bring them to one line: left, middle,
right, top, middle, bottom. The last two make the gaps between them the same.

- The tracks go along, and one `Ctrl Z` takes it all back.
- Parts never end in a pile: a row that you line up on the left becomes a column.
- A locked part stays, and the others go by it.
- If a part lies on another one afterwards, or a track finds no way, it says so.

In a schematic the same buttons line up symbols, with their wires. As a command:
`ecad line-up my-board.kicad_pcb left R1 R2 R3`.

## Why is it like this?

![A note at a chip says what it does here and why its capacitor is close enough](../pictures/why-it-is-there.webp)

Point at a part, a track or a via and press `?`. Or ask with a command:

```text
$ ecad why weather-station.kicad_pcb U1
U1
  + C9 steadies +3V3 for it from 1.3 mm away: 1.3 nH in the way, and up to 9 are fine.
    Y1, C6 and C7 are close by to serve it.
```
