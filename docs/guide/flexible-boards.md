# Boards that bend

A camera on a hinge, a watch, a board that is folded into a small case: instead of two boards with a cable between them, one
board can have a part of thin film in its middle that bends. That is called rigid-flex. Or all of the board is film, which
costs much less, and gets plates glued on where its parts are.

## A flexible part in a rigid board

1. Click **Place** at the top, then **Flexible parts and bends**. The page opens beside your board.
2. A board with two layers is asked to take four, as the two in the middle go on through the film. One click does it.
3. Click **Draw a flexible part** and pull it open over the part that is to bend. It may reach over the edge of the board.
4. Click **Bend**, then the place where the board is to be folded. The strip that you see is as wide as the bend needs.
5. Click **See it folded**. The slider folds it further or less.

Click a bend in the list to set its angle, its radius, whether it goes to the front or to the back, and tick **Bends again and
again in use** if it is a hinge. That needs a far larger radius, which is then chosen for you.

Tracks go through the film like anywhere else, also those of the autorouter. It keeps holes and the outer layers away from
where the film begins.

## A board that is film all over

Click **Make all of it flexible** and choose how thick the film is. Then click **Stiffener** and the parts: each gets a plate
on the other side of the film, so that it does not break off when the board bends. If the end of the film
itself goes into a socket for flat cables, click its contacts: they get polyimide behind them that makes the film 0.3 mm thick in
all, as most sockets want it.

## What is checked

| | Why |
| --- | --- |
| Radius | Copper on the outside of a bend that is too sharp cracks |
| Holes and parts | They break in a bend, and holes also near to where the rigid part begins |
| Tracks | They go straight over a bend, and not above each other on both sides |
| Copper where its layer ends | Nothing joins it there |
| Bends | Each goes from one edge of the film to the other, and they don't overlap |
| Stiffeners | Every part on film has one, and none reaches into a bend |
| Folded | Parts, plates and the board itself that would be in the same place |

What Falkonda can put right has a button. The same list is under **Check**.

## Files for the factory

**Make** writes everything as for other boards, and besides:

- `…-Flexible.gbr`, `…-Bends.gbr` and one Gerber file for each kind of stiffener, named by side, material and thickness.
- A sheet **Flexible parts** in the drawing, with the layers of each part, all bends with angle and radius, and the stiffeners.

**Who can make it** knows the limits for film. Few factories make rigid-flex, and they tell a price only when asked. Send them the
drawing first: they may want other film than you chose.

**Save as STEP** writes the board folded, with round bends, for whoever draws the case.

## As a command

```sh
ecad flex board.kicad_pcb                              # what bends, and what is wrong with it
ecad flex board.kicad_pcb area 20,0 40,20              # two corners, or all of them
ecad flex board.kicad_pcb bend 30,10 --angle 90 --radius 3 --down
ecad flex board.kicad_pcb change "Bend 1" --moves
ecad flex board.kicad_pcb whole --thickness 0.12       # film all over
ecad flex board.kicad_pcb stiffener J1
ecad flex board.kicad_pcb fix
ecad step board.kicad_pcb board.step --fold 50         # half folded; --flat for flat
```

KiCad opens these boards. It shows flexible parts, bends and stiffeners as rule areas with their names, and keeps them.
