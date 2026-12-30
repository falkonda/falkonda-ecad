# Compare two versions, and put two together

You changed a lot and want to know what. Or two people worked on the same board, and both changes should be in it.

## See what has changed

Open the board or the schematic, then *More → What has changed*. It begins with what fits best: the last save, or
the last commit if the project is in git.

- The list says in words what is different: "R1: Value 4k7 → 10k", "U3: Turned by 90°", a new track, another rule.
- On the design, what is new is green, and what was there before is red. All else is dark.
- Click a line to go there. Click it again to see all changes.
- The list goes along while you work, so you always see what you did since.
- What only looks different, such as a part that moved on its page, is left out. Tick **Also what only looks different** to
  see it, too.

Press **Compare with something else** for any earlier save, any commit of git, or **Another file**, such as the one that
a colleague sent.

## Bring one change back

Click a line, then **Bring this back**. Only that change goes back to how it was, and all else stays. `Ctrl Z` takes that back.

For a whole earlier version: *More → Go back to an earlier version*.

## Put the work of two people together

You both started from the same file, and each of you changed it.

1. Open yours, and press *More → What has changed*.
2. Press **Compare with something else**, then **Another file**, and choose theirs.
3. Press **Put both together**.

Before you do, the list shows what is different between you: yours is green, and theirs is red.

What only one of you changed is taken over: parts, wires, tracks, texts. Copper areas are filled again.
Where both changed the same thing, yours stays, and the list says so. Click such a line and press **Take theirs** if theirs is better.

Then press `F7`. Nobody has seen both together yet: two tracks may cross now, though each was right alone.

> It finds what you both started from in the earlier saves on your computer, or in git. If it has none, it says so. You
> can still take their changes one by one.

## With git

Git puts texts together line by line, which breaks boards and schematics. Tell it once in each copy of the project to ask
Falkonda instead:

```sh
ecad merge --git
```

From then on `git merge` and `git pull` put both sides together by parts and tracks. If both changed the same, git stops
as it always does: open the design, and *What has changed* shows the other side. When it is as you want it, save, then `git add` and `git commit`.

## With commands

```sh
ecad diff board.kicad_pcb                  # since the last commit, or else since the last save
ecad diff board.kicad_pcb --git v1.0       # since a commit, a tag or a branch
ecad diff old.kicad_pcb new.kicad_pcb      # between two files
ecad merge before.kicad_pcb mine.kicad_pcb theirs.kicad_pcb -o both.kicad_pcb
```

`--json` gives the list to other programs.
