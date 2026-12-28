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

## Why is it like this?

![A note at a chip says what it does here and why its capacitor is close enough](../pictures/why-it-is-there.webp)

Point at a part, a track or a via and press `?`. Or ask with a command:

```text
$ ecad why weather-station.kicad_pcb U1
U1
  + C9 steadies +3V3 for it from 1.3 mm away: 1.3 nH in the way, and up to 9 are fine.
    Y1, C6 and C7 are close by to serve it.
```
