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

## How good is it?

While it searches, it says which try it is ("Try 3 of at most 12") and how long it takes at most. You can take a layout
at any time. When the search is over, it says "Finished".

The first layout is the best one. Others are called by what they are best at, such as "Smallest" or "Shortest tracks".
Each has points out of 10. They tell how an experienced engineer would see the places of the
parts: capacitors right at their chips, fuses behind their plugs, sockets at the edge, equal parts in rows. Below the layouts stands what keeps the
chosen one from 10. Click a line to see the parts. Your own layout gets points too.

As a command, for any board: `ecad judge board.kicad_pcb`.

## What is printed on it

A new board says what to connect where: + and - at a battery, TX and RX at a header, RESET at a button. The words come
from the names in your schematic, so name the nets at your connectors. `ecad names board.kicad_pcb --fix` adds them to a
board that you have already, and moves names that stand at the wrong part, under another part or far from their own.
The window tells you about these too, with a button that moves them.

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

## Set the rules yourself

You don't have to: a new board starts with sizes that common factories make at their usual price. To change them,
open *Route → Rules of this board* (`Shift I`):

![The rules of a board, with the factories that can make it above them](../pictures/rules-of-a-board.webp)

- **Sizes**: track width, gap, via, hole and pairs, for all nets. Each says why it is as it is.
- **Net classes**: other sizes for some nets, such as wide tracks for a motor.
- **Limits**: the least that the check allows, and the limits of JLCPCB, PCBWay, OSH Park or AISLER with one click.

The top line says at once if a factory can't make it, or wants more money. Factories change their limits, so look at
their page before you order.

The autorouter, routing by hand, the check and KiCad all go by these rules. `Ctrl Z` takes a change back. Tracks that
are there stay as they are: press *Start over* to lay them again.

```text
$ ecad rules board.kicad_pcb track=0.25 gap=0.2 Motor.track=1.5 Motor.nets="OUT*,+24V"
$ ecad route board.kicad_pcb --again
```

On a large board, *What I want of the tracks* (`I`) also has a time after which the autorouter stops.

## By hand

- `W` lays a track, `Alt W` a pair. Others are pushed aside.
- `M` moves a part with its tracks.
- `L` makes tracks equally long.
- `X` leads all pads of a chip out.
- `P` draws a copper area, `B` fills all of them again.
- `J` goes to the next open connection.

## Why is it like this?

![A note at a chip says what it does here and why its capacitor is close enough](../pictures/why-it-is-there.webp)

Point at a part, a track or a via and press `?`. Or ask with a command:

```text
$ ecad why weather-station.kicad_pcb U1
U1
  + C9 steadies +3V3 for it from 1.3 mm away: 1.3 nH in the way, and up to 9 are fine.
    Y1, C6 and C7 are close by to serve it.
```
