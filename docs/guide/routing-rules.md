# Set the routing rules

You don't have to. A new board starts with sizes that most factories make at their usual price. This page is for
those who want control.

![The rules of a board: who can make it, then each size with its reason](../pictures/rules-of-a-board.webp)

## Change a size

1. Open the board and choose *Route → Rules of this board* (`Shift I`).
2. Under **Sizes**, click a number, type a new one and press `Enter`.
3. Read the top line. It says at once if a factory can't make it, or wants more money.
4. Press **Route all** for the connections that are missing, or **Start over** to lay all tracks again.

`Ctrl Z` takes a change back. The rules are kept in the project when you save. The autorouter, routing by hand, the
check and KiCad all go by them.

## Give some nets other sizes

1. Select tracks or pads of these nets, if they are there already.
2. Under **Net classes**, press **New net class** and give it a name.
3. Type its sizes. What is grey is as for all nets.
4. Under **Add nets**, type more names, such as `USB_*`.

## Take the limits of a factory

Under **Sizes**, look for *Who can make it* and press **Take limits**. JLCPCB, PCBWay, OSH Park and AISLER are there. The numbers
are from their own pages on 27 December 2026. Factories change them, so look there before you order.

Under **Limits** is each of them alone: the least that the check allows, such as copper to the edge or hole to hole.

## Tell the autorouter more

Press **What I want** (`I`): nets that go first, layers, no vias, and a time after which it stops.

## As a command

```sh
ecad rules board.kicad_pcb                                          # show them, and who can make it
ecad rules board.kicad_pcb track=0.25 gap=0.2                       # for all nets
ecad rules board.kicad_pcb Motor.track=1.5 Motor.nets="OUT*,+24V"   # a net class
ecad rules board.kicad_pcb factory=JLCPCB                           # limits of a factory
ecad route board.kicad_pcb --again --seconds 300                    # lay all tracks again, in at most 5 minutes
```
