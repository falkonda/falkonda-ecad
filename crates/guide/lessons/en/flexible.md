# Boards that bend
short: Film instead of the stiff sheet makes a board flexible. It joins rigid boards without plugs and cables, or is a thin board of its own.

```figure 320x138
box board 20,30 96,18 2
box board 204,30 96,18 2
box mask 100,36 120,6 1
line copper 2 24,39 296,39
frame accent 146,24 28,30 3
dot paper 40,39 3
dot paper 280,39 3
text center text 160,16 bend
text center quiet 68,64 rigid
text center quiet 160,64 film
text center quiet 252,64 rigid
text center quiet 160,104 inside copper goes on through the film,
text center quiet 160,120 the outer layers end where it begins
```

A flexible part of a rigid board keeps only the copper layers in its middle. That is called rigid-flex, and few factories make it. A board that is film all over costs much less, and gets plates glued behind its parts, so that they do not break off: stiffeners.

rule: The inside radius of a bend is at least 10 times as thick as the film, and 100 times if it bends again and again. Tracks go straight over it, and holes stay 1.5 mm away.

try: Press {Search} and type flexible. Draw the part that bends, click where it is folded, and look at it in 3D.

see: layers, edge, files
