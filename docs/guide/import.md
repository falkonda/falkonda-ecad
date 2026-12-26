# Other programs

## KiCad

Falkonda works on KiCad's own files. Open a `.kicad_pro`, `.kicad_sch` or `.kicad_pcb`, and go on in either program.
What Falkonda does not understand, it keeps and writes back. For files of KiCad 5 and older: `ecad convert FILE`.

## Altium, Eagle, EasyEDA, Allegro, OrCAD, PADS

Drop a file or a whole folder on the start screen, or press **Bring over a folder**. With a command:

```sh
ecad import design.zip my-folder
```

Every design in it becomes a project, and its libraries become your own. Your old files are not changed.

Of PADS only boards are read so far (`.asc`). Compare the result with the original before you order.

## Keys you know

On the start screen, *Keys and names as in* switches to the keys and words of KiCad, Altium, EAGLE, EasyEDA, OrCAD or
PADS.
