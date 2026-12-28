# Panels

Copies of one board on one sheet. Crate `ecad-panel`, command `ecad panel`, page "Several boards on one sheet"
(`crates/app/src/many.rs`), files through `ecad_finish::panel_files`.

- The sheet is a board of its own (`NAME-panel.kicad_pcb`), so Gerbers, drill files, lists, IPC-2581, ODB++ and drawings come from the same code as for a single board. The first copy stays where the board is.
- Each copy has its own nets (`2-GND`) and part names (`2-R7`), because the electrical test, IPC-2581 and the list of places need them apart. The print stays `R7`: the reference is hidden, and a plain text stands in its place. Patterns of net classes are written once for each copy (`settings`).
- The first of these that fits is taken: as many boards as fit on 100 mm (at most 50), or else the smallest sheet up to 250 mm that holds two. More only if a person says so.
- Grooves are chosen only for plain rectangles with nothing over the edge, copper at least 0.4 mm from it, and at least 0.6 mm thick, on sheets of 70 to 475 mm.
- Bridges are 5 mm wide with five holes of 0.6 mm, about every 55 mm. They keep 1 mm from parts. The holes reach 0.3 mm into the board if copper allows it, and otherwise lie further out, which leaves more to file.
- Grooves lie on `Cmts.User` in a group named `V-CUT`, as a line inside the outline would make it unusable. `for_the_mill` moves them to `Edge.Cuts` for the Gerber files only, where JLCPCB wants them.

## Where the numbers are from
Read on 2026-12-28.
- jlcpcb.com/help/article/pcb-panelization: 70 to 475 mm with grooves, grooves from edge to edge, extra cost under 15 mm, not with the economic assembly.
- jlcpcb.com/blog/v-cut-panelization-standards: 0.4 mm to copper, 0.6 mm thick, marks 3.85 mm from the edge, "V-CUT" on the layer of the outline.
- jlcpcb.com/blog/mouse-bite-panelization-guide: holes of 0.6 mm, 5 to 8 of them, 0.35 to 0.4 mm between them, a set every 50 to 60 mm, gaps of 1.6 or 2 mm.
- jlcpcb.com/help/article/how-do-i-order-a-panel: strips of 5 mm. jlcpcb.com/help/article/PCB-Assembly-FAQs: 250 mm for assembly.
- pcbway.com/pcb_prototype/Panel_Requirements_for_Assembly.html: three marks of 1 mm, four holes. The size of the holes (2 mm) is our own choice; no page says it in words.

## Checked
KiCad 11.0.0-rc1 opens the panels and its check finds nothing on them that it doesn't find on the single board: 30 and 4
times the course board (grooves and bridges), and three times a board with many flaws of its own. Our own check finds nothing new on the panels of the course boards. Looked at in the window on five boards, among them one
with a plug over its edge and one with copper up to its edge.

## Not done
- No factory has seen one.
- Different boards on one sheet, boards turned by half a turn, grooves and bridges mixed.
- IPC-2581, ODB++ and the drawing don't name the grooves. The edge of a round board becomes short lines, at most 0.002 mm off.
- Whether a factory wants the lists of the whole sheet or of one board is not said on their pages; ours are for the sheet.
